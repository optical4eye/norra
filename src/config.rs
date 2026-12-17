use std::{
    env, fs,
    fs::OpenOptions,
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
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
    if previous == current {
        return Ok(());
    }
    let mut document = read(path)?;
    parse(&document)?;
    if previous.display != current.display {
        let display = current.display;
        update(
            &mut document,
            "display",
            [
                ("terminal_background", value(display.terminal_background)),
                ("refresh_ms", value(display.refresh_ms as i64)),
                ("fahrenheit", value(display.fahrenheit)),
                ("temperatures", value(display.temperatures)),
                ("cpu_cores", value(display.cpu_cores)),
                ("gpu", value(display.gpu)),
            ],
        );
    }
    if previous.display.theme != current.display.theme {
        update(
            &mut document,
            "display",
            [("theme", value(current.display.theme.key()))],
        );
    }
    if previous.processes != current.processes {
        let prefs = current.processes;
        update(
            &mut document,
            "processes",
            [
                ("sort", value(prefs.sort.label())),
                ("descending", value(prefs.descending)),
            ],
        );
        let table = document["processes"]
            .as_table_like_mut()
            .expect("validated table");
        if !table.get("columns").is_some_and(Item::is_table_like) {
            table.insert("columns", Item::Table(Table::new()));
        }
        let columns = table
            .get_mut("columns")
            .and_then(Item::as_table_like_mut)
            .expect("named columns");
        for (i, key) in COLUMN_KEYS.iter().enumerate() {
            set_value(columns, key, value(prefs.columns[i + 1]));
        }
    }
    write(path, &document.to_string())
}

fn update<'a>(
    document: &mut DocumentMut,
    name: &str,
    values: impl IntoIterator<Item = (&'a str, Item)>,
) {
    let table = document
        .entry(name)
        .or_insert(Item::Table(Table::new()))
        .as_table_like_mut()
        .expect("validated config table");
    for (key, item) in values {
        set_value(table, key, item);
    }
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
    fs::create_dir_all(directory)?;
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
        fs::remove_file(path)?;
        fs::remove_dir(directory)
    }
}
