use std::{
    env, fs,
    fs::OpenOptions,
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use clap::ValueEnum;
use toml_edit::{DocumentMut, Item, Table, TableLike, value};

use crate::{
    process_ui::{Preferences, Sort},
    settings::{Display, REFRESH_INTERVALS},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Config {
    pub display: Display,
    pub processes: Preferences,
}

const COLUMN_KEYS: [&str; 6] = ["user", "cpu", "memory_percent", "memory", "io", "time"];

pub fn path() -> Option<PathBuf> {
    let directory = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(directory.join("norra").join("config.toml"))
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn read(path: &Path) -> io::Result<DocumentMut> {
    match fs::read_to_string(path) {
        Ok(content) => content.parse().map_err(|error: toml_edit::TomlError| {
            let summary = error.message();
            invalid(format!("Invalid TOML: {summary}"))
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(DocumentMut::new()),
        Err(error) => Err(error),
    }
}

pub fn load(path: &Path) -> io::Result<Config> {
    parse(&read(path)?)
}

fn field<T>(
    table: &dyn TableLike,
    key: &str,
    default: T,
    decode: impl FnOnce(&Item) -> Option<T>,
) -> io::Result<T> {
    table.get(key).map_or(Ok(default), |item| {
        decode(item).ok_or_else(|| invalid(format!("Invalid value for {key}")))
    })
}

fn parse(document: &DocumentMut) -> io::Result<Config> {
    let mut config = Config::default();
    if let Some(item) = document.get("display") {
        let table = item
            .as_table_like()
            .ok_or_else(|| invalid("Expected a display table"))?;
        let display = &mut config.display;
        display.theme = field(table, "theme", display.theme, |item| {
            crate::Theme::from_str(item.as_str()?, false).ok()
        })?;
        display.terminal_background = field(
            table,
            "terminal_background",
            display.terminal_background,
            Item::as_bool,
        )?;
        display.refresh_ms = field(table, "refresh_ms", display.refresh_ms, |item| {
            let value = u64::try_from(item.as_integer()?).ok()?;
            REFRESH_INTERVALS.contains(&value).then_some(value)
        })?;
        display.fahrenheit = field(table, "fahrenheit", display.fahrenheit, Item::as_bool)?;
        display.temperatures = field(table, "temperatures", display.temperatures, Item::as_bool)?;
        display.cpu_cores = field(table, "cpu_cores", display.cpu_cores, Item::as_bool)?;
        display.gpu = field(table, "gpu", display.gpu, Item::as_bool)?;
    }
    if let Some(item) = document.get("processes") {
        let table = item
            .as_table_like()
            .ok_or_else(|| invalid("Expected a processes table"))?;
        let prefs = &mut config.processes;
        prefs.sort = field(table, "sort", prefs.sort, |item| {
            let name = item.as_str()?;
            Sort::ALL.into_iter().find(|sort| sort.label() == name)
        })?;
        prefs.descending = field(table, "descending", prefs.descending, Item::as_bool)?;
        prefs.columns = field(table, "columns", prefs.columns, |item| {
            let mut values = prefs.columns;
            if let Some(table) = item.as_table_like() {
                for (i, key) in COLUMN_KEYS.iter().enumerate() {
                    if let Some(value) = table.get(key) {
                        values[i + 1] = value.as_bool()?;
                    }
                }
            } else {
                // Older versions wrote eight positional flags, including PID and command.
                let legacy = item.as_array()?;
                if legacy.len() != 8 {
                    return None;
                }
                for (slot, value) in values.iter_mut().zip(legacy) {
                    *slot = value.as_bool()?;
                }
                values[0] = true;
                values[7] = true;
            }
            Some(values)
        })?;
    }
    Ok(config)
}

pub fn save(path: &Path, previous: Config, current: Config) -> io::Result<()> {
    save_changes(path, Some(previous), current)
}

/// With no baseline (explicit reset), compare all known fields against disk.
pub fn save_changes(path: &Path, previous: Option<Config>, current: Config) -> io::Result<()> {
    if previous == Some(current) {
        return Ok(());
    }
    // Resolve links before replacing the file. A dangling link is an error.
    let path = match fs::symlink_metadata(path) {
        Ok(_) => fs::canonicalize(path)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => path.to_owned(),
        Err(e) => return Err(e),
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // A rename replaces the config inode. Lock a stable sibling through the
    // entire read/merge/write so two instances cannot lose each other's edits.
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path.with_added_extension("lock"))?;
    // Bound the wait even when quitting with a save in flight.
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "config lock is busy",
                    ));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(fs::TryLockError::Error(error)) => return Err(error),
        }
    }
    let mut document = read(&path)?;
    let latest = parse(&document)?;
    let previous = previous.unwrap_or(latest);
    if previous == current {
        return Ok(());
    }
    let old = previous.display;
    let new = current.display;
    if old != new {
        let table = section(&mut document, "display");
        for (key, before, after) in [
            (
                "terminal_background",
                old.terminal_background,
                new.terminal_background,
            ),
            ("fahrenheit", old.fahrenheit, new.fahrenheit),
            ("temperatures", old.temperatures, new.temperatures),
            ("cpu_cores", old.cpu_cores, new.cpu_cores),
            ("gpu", old.gpu, new.gpu),
        ] {
            if before != after {
                set_value(table, key, value(after));
            }
        }
        if old.refresh_ms != new.refresh_ms {
            set_value(table, "refresh_ms", value(new.refresh_ms as i64));
        }
        if old.theme != new.theme {
            set_value(table, "theme", value(new.theme.key()));
        }
    }
    let old = previous.processes;
    let new = current.processes;
    if old != new {
        let table = section(&mut document, "processes");
        if old.sort != new.sort {
            set_value(table, "sort", value(new.sort.label()));
        }
        if old.descending != new.descending {
            set_value(table, "descending", value(new.descending));
        }
        if !table.get("columns").is_some_and(Item::is_table_like) {
            table.insert("columns", Item::Table(Table::new()));
        }
        let columns = table
            .get_mut("columns")
            .and_then(Item::as_table_like_mut)
            .expect("named columns");
        for (i, key) in COLUMN_KEYS.iter().enumerate() {
            let index = i + 1;
            let visible = if old.columns[index] != new.columns[index] {
                new.columns[index]
            } else {
                latest.processes.columns[index]
            };
            set_value(columns, key, value(visible));
        }
    }
    write(&path, &document.to_string())
}

fn section<'a>(document: &'a mut DocumentMut, name: &str) -> &'a mut dyn TableLike {
    document
        .entry(name)
        .or_insert(Item::Table(Table::new()))
        .as_table_like_mut()
        .expect("validated config table")
}

fn set_value(table: &mut dyn TableLike, key: &str, mut item: Item) {
    if let Some(existing) = table.get(key).and_then(Item::as_value)
        && let Some(replacement) = item.as_value_mut()
    {
        *replacement.decor_mut() = existing.decor().clone();
    }
    table.insert(key, item);
}

fn write(path: &Path, content: &str) -> io::Result<()> {
    let directory = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = directory.join(format!(".norra-{}-{timestamp}.tmp", std::process::id()));
    let mode = match fs::metadata(path) {
        Ok(meta) if meta.is_file() => meta.permissions().mode() & 0o600,
        Ok(_) => return Err(invalid("Expected a regular config file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => 0o600,
        Err(error) => return Err(error),
    };
    let mut file = OpenOptions::new()
        .mode(mode)
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = file
        .write_all(content.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_file_and_named_columns_survive_updates() -> io::Result<()> {
        let path = env::temp_dir().join(format!("norra-columns-{}.toml", std::process::id()));
        let mut config = Config::default();
        config.processes.columns[2] = false;
        save(&path, Config::default(), config)?;
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        assert!(fs::read_to_string(&path)?.contains("cpu = false"));
        assert!(load(&path)? == config);
        fs::write(
            &path,
            "[processes]\ncolumns=[true,true,false,true,true,true,true,true]",
        )?;
        assert!(load(&path)? == config);
        save(&path, config, Config::default())?;
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        fs::write(&path, "[processes.columns]\nfuture=true")?;
        save(&path, Config::default(), config)?;
        assert!(fs::read_to_string(&path)?.contains("future=true"));
        fs::remove_file(path.with_added_extension("lock"))?;
        fs::remove_file(path)
    }

    #[test]
    fn legacy_config_round_trips_and_invalid_files_are_preserved() -> io::Result<()> {
        let directory = env::temp_dir().join(format!("norra-config-test-{}", std::process::id()));
        fs::create_dir(&directory)?;
        let path = directory.join("config.toml");
        let default = Config::default();
        assert!(load(&path)? == default);
        save(&path, default, default)?;
        assert!(!path.exists());

        fs::write(
            &path,
            "[processes]\nsort = 'PID' # sort\ndescending = false\n\n[other]\nkey = 'a#b'\n",
        )?;
        let legacy = load(&path)?;
        assert_eq!(legacy.processes.sort, Sort::Pid);
        let mut current = legacy;
        current.display.refresh_ms = 2000;
        current.display.gpu = false;
        save(&path, legacy, current)?;
        assert!(load(&path)? == current);
        let updated = fs::read_to_string(&path)?;
        assert!(updated.contains("sort = 'PID' # sort"));
        assert!(updated.contains("key = 'a#b'"));

        save(&path, current, default)?;
        assert!(load(&path)? == default);

        let malformed = "[display]\nrefresh_ms = -1\n";
        fs::write(&path, malformed)?;
        assert!(
            load(&path)
                .err()
                .is_some_and(|error| error.kind() == io::ErrorKind::InvalidData)
        );
        assert_eq!(
            save(&path, default, current).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read_to_string(&path)?, malformed);
        fs::remove_file(path.with_added_extension("lock"))?;
        fs::remove_file(path)?;
        fs::remove_dir(directory)
    }

    #[test]
    fn concurrent_sessions_merge_independent_changes() -> io::Result<()> {
        let path = env::temp_dir().join(format!("norra-merge-{}.toml", std::process::id()));
        fs::write(&path, "# keep this comment\n[display]\ngpu = true\n")?;
        let initial = load(&path)?;
        let mut first = initial;
        first.display.fahrenheit = true;
        first.processes.columns[1] = false;
        first.processes.sort = Sort::Pid;
        let mut second = initial;
        second.display.theme = crate::Theme::Nord;
        second.processes.columns[2] = false;
        second.processes.descending = false;
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let a = scope.spawn(|| {
                barrier.wait();
                save(&path, initial, first)
            });
            barrier.wait();
            save(&path, initial, second)?;
            a.join().unwrap()
        })?;
        let merged = load(&path)?;
        assert!(merged.display.fahrenheit);
        assert_eq!(merged.display.theme, crate::Theme::Nord);
        assert_eq!(merged.processes.sort, Sort::Pid);
        assert!(!merged.processes.descending);
        assert_eq!(&merged.processes.columns[1..3], &[false, false]);
        assert!(fs::read_to_string(&path)?.contains("# keep this comment"));
        fs::remove_file(path.with_added_extension("lock"))?;
        fs::remove_file(path)
    }

    #[test]
    fn saving_through_a_relative_link_preserves_it_and_rejects_dangling_links() -> io::Result<()> {
        let dir = env::temp_dir().join(format!("norra-links-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let path = dir.join("config.toml");
        let target = dir.join("settings.toml");
        std::os::unix::fs::symlink("settings.toml", &path)?;
        let initial = Config::default();
        let mut new = initial;
        new.display.theme = crate::Theme::Ember;
        assert_eq!(
            save(&path, initial, new).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert!(path.is_symlink());
        fs::write(&target, "# settings\n")?;
        save(&path, initial, new)?;
        assert_eq!(fs::read_link(&path)?, Path::new("settings.toml"));
        assert!(load(&target)? == new);
        fs::remove_file(target.with_added_extension("lock"))?;
        fs::remove_file(target)?;
        fs::remove_file(path)?;
        fs::remove_dir(dir)
    }
}
