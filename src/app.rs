use super::Args;
use crossterm::event::Event;
use norra::{
    config::{self, Config},
    interaction::{self, Action, VIEWS, View},
    metrics::{self, Process, ProcessId, ProcessSignal, Snapshot},
    overview::{self, Navigation, Overview},
    process_ui::{self, COLUMNS, Modal, ProcessUi, Sort},
    settings::Setting,
};
use std::{io, path::PathBuf, sync::Arc};

#[derive(Default)]
enum PendingSave {
    #[default]
    Clean,
    Changes,
    Reset,
}

pub(crate) struct App {
    pub(crate) state: Overview,
    pub(crate) navigation: Navigation,
    pub(crate) snapshot: Snapshot,
    follow_process: bool,
    pub(crate) quit: bool,
    path: Option<PathBuf>,
    pub(crate) applied: Config,
    persisted: Config,
    pending: PendingSave,
    saving: Option<std::thread::JoinHandle<io::Result<Config>>>,
    theme_override: bool,
    pub(crate) refresh: Arc<metrics::Refresh>,
}

impl App {
    pub(crate) fn new(args: Args) -> Self {
        let state = Overview {
            gpu: !args.no_gpu,
            selected: 0,
            help: None,
        };

        let mut navigation = Navigation {
            view: args.view.unwrap_or_default(),
            ..Navigation::default()
        };
        let path = args.config.or_else(config::path);
        let persisted = match path.as_deref().map(config::load).transpose() {
            Ok(config) => config.unwrap_or_default(),
            Err(error) => {
                navigation.processes.modal =
                    Some(Modal::Message(format!("Cannot load preferences: {error}")));
                Config::default()
            }
        };
        navigation.display = persisted.display;
        if let Some(theme) = args.theme {
            navigation.display.theme = theme;
        }
        navigation.processes.preferences = persisted.processes;
        let refresh = Arc::new(metrics::Refresh::new(persisted.display.refresh_ms));
        App {
            state,
            navigation,
            path,
            persisted,
            applied: persisted,
            pending: PendingSave::Clean,
            saving: None,
            theme_override: args.theme.is_some(),
            snapshot: Snapshot::default(),
            follow_process: false,
            quit: false,
            refresh,
        }
    }

    pub(crate) fn save_preferences(&mut self) {
        if let Err(error) = self.sync_preferences(false) {
            self.navigation.settings = None;
            self.navigation.processes.modal =
                Some(Modal::Message(format!("Cannot save preferences: {error}")));
        }
    }

    pub(crate) fn flush_preferences(&mut self) -> io::Result<()> {
        self.sync_preferences(true)
    }

    fn sync_preferences(&mut self, flush: bool) -> io::Result<()> {
        let mut current = Config {
            display: self.navigation.display,
            processes: self.navigation.processes.preferences,
        };
        // A CLI override must not leak into unrelated settings writes.
        if self.theme_override {
            current.display.theme = self.persisted.display.theme;
        }
        if current != self.applied {
            if current.display.refresh_ms != self.applied.display.refresh_ms {
                self.refresh.set(current.display.refresh_ms);
            }
            self.applied = current;
            if matches!(self.pending, PendingSave::Clean) {
                self.pending = PendingSave::Changes;
            }
        }

        // Only one writer at a time. Coalesce edits while it holds the lock.
        if self
            .saving
            .as_ref()
            .is_some_and(|job| !flush && !job.is_finished())
        {
            return Ok(());
        }
        if let Some(job) = self.saving.take() {
            self.persisted = job
                .join()
                .map_err(|_| io::Error::other("Preferences writer failed"))??;
        }
        let previous = match std::mem::take(&mut self.pending) {
            PendingSave::Clean => return Ok(()),
            PendingSave::Changes if current == self.persisted => return Ok(()),
            PendingSave::Changes => Some(self.persisted),
            PendingSave::Reset => None,
        };
        let path = self
            .path
            .clone()
            .ok_or_else(|| io::Error::other("No config path available"))?;
        let save = move || {
            config::save_changes(&path, previous, current)?;
            Ok(current)
        };
        if flush {
            self.persisted = save()?;
        } else {
            self.saving = Some(std::thread::Builder::new().spawn(save)?);
        }
        Ok(())
    }

    pub(crate) fn update(&mut self, latest: Snapshot) {
        let ui = &self.navigation.processes;
        if ui.direct_order() {
            let previous = self
                .snapshot
                .processes
                .get(self.state.selected)
                .map(|process| process.id);
            self.state.selected = selection_after_refresh(
                self.follow_process.then_some(self.state.selected),
                &self.snapshot.processes,
                &latest.processes,
            );
            self.follow_process &= previous.is_some()
                && previous
                    == latest
                        .processes
                        .get(self.state.selected)
                        .map(|process| process.id);
        } else {
            let id = self
                .follow_process
                .then(|| selected_id(ui, &self.state, &self.snapshot))
                .flatten();
            restore_selection(&mut self.state, ui, &latest, id, &mut self.follow_process);
        }
        self.snapshot = latest;
    }
    pub(crate) fn input(&mut self, input: Event, width: u16, height: u16) {
        let context = self.navigation.context(self.state.help.is_some());
        if let Event::Paste(text) = input {
            if context == interaction::Context::Search && context.fits(width, height) {
                let ui = &mut self.navigation.processes;
                let id =
                    selected_id(ui, &self.state, &self.snapshot).filter(|_| self.follow_process);
                ui.query.extend(
                    text.chars()
                        .filter(|ch| !ch.is_control())
                        .take(256usize.saturating_sub(ui.query.chars().count())),
                );
                restore_selection(
                    &mut self.state,
                    ui,
                    &self.snapshot,
                    id,
                    &mut self.follow_process,
                );
            }
            return;
        }
        let Event::Key(key) = input else {
            return;
        };
        let Some(action) = interaction::action(context, key) else {
            return;
        };
        if !context.fits(width, height) && !matches!(action, Action::Back | Action::Quit) {
            return;
        }
        if self.navigation.metrics_unavailable
            && (action == Action::Signal
                || context == interaction::Context::Signal && action == Action::Confirm)
        {
            return;
        }
        self.action(action, height);
    }
    fn action(&mut self, action: Action, height: u16) {
        let state = &mut self.state;
        let navigation = &mut self.navigation;
        let snapshot = &self.snapshot;
        let follow_process = &mut self.follow_process;
        if let Some(offset) = state.help {
            let limit = overview::help_scroll_limit(height);
            state.help = if action == Action::Back {
                None
            } else {
                Some(move_selection(action, offset.min(limit), limit).unwrap_or(offset))
            };
            return;
        }
        if let Some(cursor) = navigation.menu {
            match action {
                Action::Open => {
                    navigation.view = VIEWS[cursor].2;
                    navigation.menu = None;
                }
                Action::Switch(view) => {
                    navigation.view = view;
                    navigation.menu = None;
                }
                Action::Back => navigation.menu = None,
                action => {
                    navigation.menu =
                        move_selection(action, cursor, VIEWS.len() - 1).or(Some(cursor))
                }
            }
            return;
        }

        if navigation.settings.is_some() {
            let previous = navigation.display.theme;
            let reset = settings_action(action, navigation, state.gpu);
            if reset || previous != navigation.display.theme {
                self.theme_override = false;
            }
            if reset {
                self.pending = PendingSave::Reset;
                let id = selected_id(&navigation.processes, state, snapshot);
                navigation.processes.preferences = Config::default().processes;
                restore_selection(state, &navigation.processes, snapshot, id, follow_process);
            }
            return;
        }

        if navigation.processes.previous_query.is_some()
            || navigation.processes.modal.is_some()
            || matches!(
                action,
                Action::Search
                    | Action::Sort
                    | Action::Columns
                    | Action::Details
                    | Action::Signal
                    | Action::Tree
                    | Action::Left
                    | Action::Right
            )
            || action == Action::Back
                && matches!(navigation.view, View::Overview | View::Processes)
                && !navigation.processes.query.is_empty()
        {
            process_action(
                action,
                state,
                &mut navigation.processes,
                snapshot,
                follow_process,
            );
            return;
        }

        match action {
            Action::Quit => {
                self.quit = true;
                return;
            }
            Action::Help => {
                state.help = Some(0);
                return;
            }
            Action::Views => {
                navigation.menu = Some(navigation.view.index());
                return;
            }
            Action::Settings => {
                navigation.settings = Some(Default::default());
                return;
            }
            Action::Switch(view) => {
                navigation.view = view;
                return;
            }
            Action::Back => {
                navigation.view = View::Overview;
                return;
            }
            _ => {}
        }

        match navigation.view {
            View::Cpu if navigation.display.cpu_cores => {
                let limit = overview::cpu_rows(height, Some(snapshot));
                if let Some(offset) =
                    move_selection(action, navigation.cpu_offset.min(limit), limit)
                {
                    navigation.cpu_offset = offset;
                }
                return;
            }
            View::Network | View::Disk => {
                let choices = overview::device_choices(navigation.view, Some(snapshot));
                let preferred = if navigation.view == View::Disk {
                    &mut navigation.disk
                } else {
                    &mut navigation.network
                };
                let selected = choices
                    .iter()
                    .position(|choice| *choice == preferred.as_deref())
                    .unwrap_or_default();
                if let Some(index) = move_selection(action, selected, choices.len() - 1) {
                    *preferred = choices[index].map(str::to_owned);
                }
                return;
            }
            View::Cpu | View::Gpu | View::Memory => return,
            View::Overview | View::Processes => {}
        }

        let count = process_ui::items(&navigation.processes, snapshot).len();
        if let Some(selected) = move_selection(action, state.selected, count.saturating_sub(1)) {
            state.selected = selected;
            *follow_process = count != 0;
        }
    }
}

mod actions;
use actions::*;
#[cfg(test)]
mod tests {
    use super::*;
    use norra::metrics::ProcessId;

    fn test_app() -> App {
        App::new(Args {
            command: None,
            theme: None,
            no_gpu: false,
            view: None,
            config: Some(
                std::env::temp_dir().join(format!("norra-app-{}.toml", std::process::id())),
            ),
        })
    }

    fn key(code: crossterm::event::KeyCode) -> Event {
        Event::Key(crossterm::event::KeyEvent::new(
            code,
            crossterm::event::KeyModifiers::NONE,
        ))
    }

    #[test]
    fn cli_theme_is_temporary_until_an_explicit_change_or_reset() -> io::Result<()> {
        use clap::Parser;
        use crossterm::event::KeyCode;
        use norra::Theme;
        use std::fs;
        let path = std::env::temp_dir().join(format!("norra-themes-{}.toml", std::process::id()));
        let start = |args: &[&str]| {
            let mut args = Args::try_parse_from(args).unwrap();
            args.config = Some(path.clone());
            App::new(args)
        };
        let mut app = start(&["norra", "--theme", "ember"]);
        app.flush_preferences()?;
        assert!(!path.exists());
        assert_eq!(app.navigation.display.theme, Theme::Ember);
        let mut app = start(&["norra"]);
        assert_eq!(app.navigation.display.theme, Theme::Norra);
        app.action(Action::Settings, 24);
        app.action(Action::Down, 24);
        app.input(key(KeyCode::Right), 80, 24);
        assert_eq!(app.navigation.display.theme, Theme::Nord);
        app.flush_preferences()?;
        assert_eq!(start(&["norra"]).navigation.display.theme, Theme::Nord);
        let original = fs::read_to_string(&path)?;
        let mut app = start(&["norra", "--theme", "norra"]);
        app.flush_preferences()?;
        assert_eq!(app.navigation.display.theme, Theme::Norra);
        assert_eq!(fs::read_to_string(&path)?, original);
        app.action(Action::Settings, 24);
        app.input(key(KeyCode::Right), 80, 24);
        app.flush_preferences()?;
        let saved = config::load(&path)?;
        assert!(saved.display.terminal_background);
        assert_eq!(saved.display.theme, Theme::Nord);
        app.action(Action::Down, 24);
        app.input(key(KeyCode::Left), 80, 24);
        assert_eq!(app.navigation.display.theme, Theme::Ember);
        app.flush_preferences()?;
        assert_eq!(start(&["norra"]).navigation.display.theme, Theme::Ember);
        let mut app = start(&["norra", "--theme", "nord"]);
        app.action(Action::Settings, 24);
        app.action(Action::Last, 24);
        app.action(Action::Confirm, 24);
        app.action(Action::Confirm, 24);
        app.flush_preferences()?;
        assert_eq!(app.navigation.display.theme, Theme::Norra);
        assert!(config::load(&path)? == Config::default());
        fs::remove_file(path.with_added_extension("lock"))?;
        fs::remove_file(path)
    }

    #[test]
    fn reset_also_clears_another_instances_changes() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!("norra-reset-{}.toml", std::process::id()));
        let mut app = test_app();
        app.path = Some(path.clone());
        std::fs::write(
            &path,
            "custom = 42 # keep\n[display]\ntheme = 'nord'\n[processes]\ndescending = false\n",
        )?;
        assert!(config::load(&path)? != Config::default());
        app.action(Action::Settings, 24);
        app.action(Action::Last, 24);
        app.action(Action::Confirm, 24);
        app.action(Action::Confirm, 24);
        app.save_preferences();
        app.flush_preferences()?;
        assert!(config::load(&path)? == Config::default());
        assert!(std::fs::read_to_string(&path)?.contains("custom = 42 # keep"));
        std::fs::remove_file(path.with_added_extension("lock"))?;
        std::fs::remove_file(path)
    }

    #[test]
    fn edits_during_a_locked_save_are_flushed_on_exit() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!("norra-busy-{}.toml", std::process::id()));
        let mut app = test_app();
        app.path = Some(path.clone());
        let lock = std::fs::File::create(path.with_added_extension("lock"))?;
        lock.lock()?;
        app.navigation.display.fahrenheit = true;
        app.save_preferences();
        assert!(app.saving.is_some());
        app.navigation.display.theme = norra::Theme::Ember;
        app.save_preferences();
        drop(lock);
        app.flush_preferences()?;
        assert!(config::load(&path)?.display == app.navigation.display);
        std::fs::remove_file(path.with_added_extension("lock"))?;
        std::fs::remove_file(path)
    }

    #[test]
    fn invalid_theme_lists_the_choices() {
        use clap::Parser;
        let err = Args::try_parse_from(["norra", "--theme", "unknown"])
            .err()
            .unwrap()
            .to_string();
        for word in ["unknown", "norra", "nord", "ember"] {
            assert!(err.contains(word), "{err}");
        }
    }

    #[test]
    fn paste_only_edits_search() {
        let mut app = test_app();
        app.snapshot.processes.push(process(0, 0));
        app.input(Event::Paste("k\r".into()), 80, 24);
        assert!(app.navigation.processes.modal.is_none());
        app.action(Action::Signal, 24);
        app.input(Event::Paste("\r".into()), 80, 24);
        assert!(matches!(
            app.navigation.processes.modal,
            Some(Modal::Signal { .. })
        ));
        app.action(Action::Back, 24);
        app.action(Action::Search, 24);
        app.input(Event::Paste(format!("k\r\n{}", "界".repeat(300))), 80, 24);
        let ui = &app.navigation.processes;
        assert!(ui.query.starts_with("k界"));
        assert_eq!(ui.query.chars().count(), 256);
        assert!(ui.previous_query.is_some());
    }

    #[test]
    fn resizing_blocks_hidden_confirmation_and_stale_signals() {
        use crossterm::event::KeyCode::Enter;
        let mut app = test_app();
        app.action(Action::Settings, 24);
        app.action(Action::Right, 24);
        app.action(Action::Last, 24);
        app.input(key(Enter), 80, 24);
        app.input(key(Enter), 15, 3);
        assert!(app.navigation.display.terminal_background);
        assert!(app.navigation.settings.as_ref().unwrap().confirm_reset);
        app.input(key(Enter), 80, 24);
        assert!(!app.navigation.display.terminal_background);
        app.action(Action::Back, 24);
        app.snapshot.processes.push(process(0, 0));
        app.action(Action::Signal, 24);
        app.input(key(Enter), 24, 6);
        assert!(matches!(
            app.navigation.processes.modal,
            Some(Modal::Signal { .. })
        ));
        app.navigation.metrics_unavailable = true;
        app.input(key(Enter), 80, 24);
        assert!(matches!(
            app.navigation.processes.modal,
            Some(Modal::Signal { .. })
        ));
    }

    #[test]
    fn fixed_columns_and_cli_disabled_settings_are_skipped() {
        let mut app = test_app();
        app.action(Action::Columns, 24);
        app.action(Action::First, 24);
        assert!(matches!(
            app.navigation.processes.modal,
            Some(Modal::Columns(1))
        ));
        app.action(Action::Last, 24);
        assert!(matches!(
            app.navigation.processes.modal,
            Some(Modal::Columns(6))
        ));
        app.action(Action::Back, 24);
        app.state.gpu = false;
        app.action(Action::Settings, 24);
        app.action(Action::Last, 24);
        app.action(Action::Up, 24);
        assert!(Setting::ALL[app.navigation.settings.unwrap().cursor] == Setting::CpuCores);
    }

    fn process(pid: u32, started: u64) -> Process {
        Process {
            parent_pid: 0,
            id: ProcessId { pid, started },
            user: None,
            command: String::new(),
            cpu_ns: None,
            cpu_percent: None,
            memory_bytes: None,
            disk_bytes: None,
        }
    }

    #[test]
    fn tree_keys_keep_process_identity_across_views_and_refresh() {
        use crossterm::event::KeyCode::*;
        let mut app = test_app();
        let sample = || {
            let mut child = process(42, 2);
            child.parent_pid = 1;
            Snapshot {
                processes: vec![child, process(1, 1), process(7, 3)],
                ..Default::default()
            }
        };
        app.update(sample());
        app.input(key(Char('t')), 100, 30);
        assert_eq!(app.state.selected, 1);
        app.input(key(Up), 100, 30);
        app.input(key(Left), 100, 30);
        app.input(key(Char('7')), 100, 30);
        let mut latest = sample();
        latest.processes.swap(1, 2);
        app.update(latest);
        assert_eq!(
            process_ui::items(&app.navigation.processes, &app.snapshot).len(),
            2
        );
        assert_eq!(app.state.selected, 1);
        app.input(key(Right), 100, 30);
        app.input(key(Down), 100, 30);
        app.input(key(Char('k')), 100, 30);
        assert!(
            matches!(&app.navigation.processes.modal, Some(Modal::Signal {target, ..}) if target.id.pid == 42)
        );
        app.input(key(Esc), 100, 30);
        app.input(key(Char('t')), 100, 30);
        assert_eq!(app.state.selected, 0);
    }

    #[test]
    fn initial_selection_stays_at_top_when_cpu_sampling_reorders_processes() {
        let initial = [process(1, 1), process(42, 2), process(73, 3)];
        let sampled = [process(73, 3), process(42, 2), process(1, 1)];

        assert_eq!(selection_after_refresh(None, &initial, &sampled), 0);
        assert_eq!(selection_after_refresh(Some(0), &initial, &sampled), 2);
    }

    #[test]
    fn followed_process_keeps_its_identity_across_reordering_and_pid_reuse() {
        let initial = [process(1, 1), process(42, 2), process(73, 3)];
        let reordered = [process(42, 2), process(73, 3), process(1, 1)];
        let reused = [process(42, 4), process(1, 1), process(73, 3)];

        assert_eq!(selection_after_refresh(Some(1), &initial, &reordered), 0);
        assert_eq!(selection_after_refresh(Some(1), &initial, &reused), 0);
        assert_eq!(selection_after_refresh(Some(1), &initial, &[]), 0);
    }

    #[test]
    fn process_search_cancel_and_sort_preserve_the_selected_process() {
        let mut state = Overview {
            gpu: true,
            selected: 1,
            help: None,
        };
        let mut ui = ProcessUi::default();

        let mut snapshot = Snapshot::default();
        let mut window = process(398, 2);
        window.command = "_WindowServer".into();
        snapshot.processes = vec![process(1, 1), window];
        let mut follow = true;
        let mut apply =
            |action| process_action(action, &mut state, &mut ui, &snapshot, &mut follow);
        apply(Action::Search);
        for ch in "_WINDOW".chars() {
            apply(Action::Text(ch));
        }
        apply(Action::Confirm);
        apply(Action::Search);
        apply(Action::Erase);
        apply(Action::Back);
        apply(Action::Back);
        apply(Action::Sort);
        apply(Action::Down);
        apply(Action::Left);
        apply(Action::Confirm);

        assert!(ui.query.is_empty());
        assert!(ui.previous_query.is_none());
        assert!(ui.modal.is_none());
        assert_eq!(ui.preferences.sort, Sort::MemPercent);
        assert!(!ui.preferences.descending);
        assert_eq!(
            selected_id(&ui, &state, &snapshot).map(|id| id.pid),
            Some(398)
        );
    }

    #[test]
    fn settings_reset_requires_confirmation_and_preserves_the_active_view() {
        let mut navigation = Navigation {
            view: View::Disk,
            settings: Some(Default::default()),
            ..Default::default()
        };
        assert!(!settings_action(Action::Right, &mut navigation, true));
        assert!(navigation.display.terminal_background);
        assert!(!settings_action(Action::Last, &mut navigation, true));
        assert!(!settings_action(Action::Confirm, &mut navigation, true));
        assert!(!settings_action(Action::Back, &mut navigation, true));
        assert!(navigation.display.terminal_background);
        assert!(!settings_action(Action::Confirm, &mut navigation, true));
        assert!(settings_action(Action::Confirm, &mut navigation, true));
        assert!(!navigation.display.terminal_background);
        assert!(!settings_action(Action::Back, &mut navigation, true));
        assert!(navigation.settings.is_none());
        assert_eq!(navigation.view, View::Disk);
    }
}
