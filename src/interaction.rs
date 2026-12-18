use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum View {
    #[default]
    Overview,
    Cpu,
    Memory,
    Gpu,
    Network,
    Disk,
    Processes,
}

pub const VIEWS: [(char, &str, View); 7] = [
    ('1', "Overview", View::Overview),
    ('2', "CPU", View::Cpu),
    ('3', "Memory", View::Memory),
    ('4', "GPU", View::Gpu),
    ('5', "Network", View::Network),
    ('6', "Disk", View::Disk),
    ('7', "Processes", View::Processes),
];

impl View {
    pub fn label(self) -> &'static str {
        VIEWS[self.index()].1
    }

    pub fn index(self) -> usize {
        self as usize
    }

    fn has_rows(self) -> bool {
        matches!(
            self,
            Self::Overview | Self::Cpu | Self::Processes | Self::Network | Self::Disk
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Context {
    Screen(View),
    Help,
    Views,
    Search,
    Sort,
    Columns,
    Details,
    Signal,
    Settings,
    ResetSettings,
}

impl Context {
    pub fn fits(self, width: u16, height: u16) -> bool {
        match self {
            Self::Signal => width >= 42 && height >= 8,
            Self::ResetSettings => width >= 40 && height >= 4,
            Self::Settings => width >= 32 && height >= 4,
            Self::Columns | Self::Sort => width >= 24 && height >= 4,
            _ => width >= 16 && height >= 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Help,
    Views,
    Open,
    Switch(View),
    Back,
    Quit,
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    Search,
    Sort,
    Columns,
    Details,
    Signal,
    Tree,
    Settings,
    Confirm,
    Left,
    Right,
    Erase,
    Text(char),
}

#[derive(Clone, Copy)]
enum Scope {
    Movement,
    Screen,
    ProcessScreen,
    Back,
    Only(Context),
}

pub struct Shortcut {
    code: KeyCode,
    pub(crate) action: Action,
    scope: Scope,
    pub key: &'static str,
    pub label: &'static str,
    pub footer: bool,
}

impl Shortcut {
    pub(crate) fn available(&self, context: Context) -> bool {
        match self.scope {
            Scope::Movement => match context {
                Context::Screen(view) => view.has_rows(),
                Context::Views
                | Context::Help
                | Context::Sort
                | Context::Columns
                | Context::Settings
                | Context::Signal => true,
                _ => false,
            },
            Scope::Screen => matches!(context, Context::Screen(_)),
            Scope::ProcessScreen => {
                matches!(context, Context::Screen(View::Overview | View::Processes))
            }
            Scope::Back => matches!(
                context,
                Context::Views
                    | Context::Search
                    | Context::Sort
                    | Context::Columns
                    | Context::Details
                    | Context::Signal
                    | Context::Settings
                    | Context::Screen(
                        View::Overview
                            | View::Cpu
                            | View::Memory
                            | View::Gpu
                            | View::Network
                            | View::Disk
                            | View::Processes
                    )
            ),
            Scope::Only(required) => required == context,
        }
    }
}

pub struct ShortcutGroup {
    pub label: &'static str,
    pub entries: &'static [Shortcut],
}

pub const GROUPS: &[ShortcutGroup] = {
    use KeyCode::{Backspace, Char, Enter};
    use Scope::{Only, Screen};
    &[
        ShortcutGroup {
            label: "Navigation",
            entries: &[
                movement(KeyCode::Up, Action::Up, "↑", "Up"),
                movement(KeyCode::Down, Action::Down, "↓", "Down"),
                movement(KeyCode::PageUp, Action::PageUp, "PgUp", "Page up"),
                movement(KeyCode::PageDown, Action::PageDown, "PgDn", "Page down"),
            ],
        },
        ShortcutGroup {
            label: "Processes",
            entries: &[
                movement(KeyCode::Home, Action::First, "Home", "First row"),
                movement(KeyCode::End, Action::Last, "End", "Last row"),
                process(Char('/'), Action::Search, "/", "Search"),
                process(Char('s'), Action::Sort, "s", "Sort"),
                shortcut(
                    Char('c'),
                    Action::Columns,
                    Only(Context::Screen(View::Processes)),
                    "c",
                    "Columns",
                    true,
                ),
                process(Enter, Action::Details, "Enter", "Details"),
                process(Char('k'), Action::Signal, "k", "Signal"),
                process(Char('t'), Action::Tree, "t", "Tree"),
                shortcut(
                    KeyCode::Left,
                    Action::Left,
                    Scope::ProcessScreen,
                    "←",
                    "Collapse branch",
                    false,
                ),
                shortcut(
                    KeyCode::Right,
                    Action::Right,
                    Scope::ProcessScreen,
                    "→",
                    "Expand branch",
                    false,
                ),
                confirm(Context::Search, "Apply"),
                shortcut(
                    Backspace,
                    Action::Erase,
                    Only(Context::Search),
                    "Backspace",
                    "Erase",
                    false,
                ),
                left(Context::Sort, "Ascending"),
                right(Context::Sort, "Descending"),
                confirm(Context::Sort, "Apply"),
                confirm(Context::Columns, "Toggle"),
                confirm(Context::Signal, "Confirm"),
                back(Only(Context::Signal), "Cancel"),
            ],
        },
        ShortcutGroup {
            label: "Views",
            entries: &[
                shortcut(Char('v'), Action::Views, Screen, "v", "Views", true),
                shortcut(
                    Enter,
                    Action::Open,
                    Only(Context::Views),
                    "Enter",
                    "Open",
                    true,
                ),
            ],
        },
        ShortcutGroup {
            label: "Application",
            entries: &[
                shortcut(Char(','), Action::Settings, Screen, ",", "Settings", true),
                left(Context::Settings, "Previous value"),
                right(Context::Settings, "Next value"),
                confirm(Context::Settings, "Change / Reset"),
                confirm(Context::ResetSettings, "Reset"),
                back(Only(Context::ResetSettings), "Cancel"),
                shortcut(Char('?'), Action::Help, Screen, "?", "Help", true),
                shortcut(Char('q'), Action::Quit, Screen, "q", "Quit", true),
                back(Scope::Back, "Back"),
                back(Only(Context::Help), "Close help"),
            ],
        },
    ]
};

const fn shortcut(
    code: KeyCode,
    action: Action,
    scope: Scope,
    key: &'static str,
    label: &'static str,
    footer: bool,
) -> Shortcut {
    Shortcut {
        code,
        action,
        scope,
        key,
        label,
        footer,
    }
}

const fn movement(
    code: KeyCode,
    action: Action,
    key: &'static str,
    label: &'static str,
) -> Shortcut {
    shortcut(code, action, Scope::Movement, key, label, false)
}

const fn process(
    code: KeyCode,
    action: Action,
    key: &'static str,
    label: &'static str,
) -> Shortcut {
    shortcut(code, action, Scope::ProcessScreen, key, label, true)
}

const fn left(context: Context, label: &'static str) -> Shortcut {
    shortcut(
        KeyCode::Left,
        Action::Left,
        Scope::Only(context),
        "←",
        label,
        false,
    )
}

const fn right(context: Context, label: &'static str) -> Shortcut {
    shortcut(
        KeyCode::Right,
        Action::Right,
        Scope::Only(context),
        "→",
        label,
        false,
    )
}

const fn confirm(context: Context, label: &'static str) -> Shortcut {
    shortcut(
        KeyCode::Enter,
        Action::Confirm,
        Scope::Only(context),
        "Enter",
        label,
        true,
    )
}

const fn back(scope: Scope, label: &'static str) -> Shortcut {
    shortcut(KeyCode::Esc, Action::Back, scope, "Esc", label, true)
}

fn shortcuts(context: Context) -> impl Iterator<Item = &'static Shortcut> {
    GROUPS
        .iter()
        .flat_map(|group| group.entries)
        .filter(move |shortcut| shortcut.available(context))
}

pub fn footer(context: Context) -> impl Iterator<Item = &'static Shortcut> {
    const ORDER: [Action; 13] = [
        Action::Help,
        Action::Search,
        Action::Sort,
        Action::Columns,
        Action::Details,
        Action::Signal,
        Action::Tree,
        Action::Views,
        Action::Open,
        Action::Settings,
        Action::Confirm,
        Action::Quit,
        Action::Back,
    ];
    ORDER
        .into_iter()
        .filter(move |&action| match action {
            Action::Quit => context == Context::Screen(View::Overview),
            Action::Back => context != Context::Screen(View::Overview),
            Action::Settings => context != Context::Screen(View::Processes),
            _ => true,
        })
        .filter_map(move |action| {
            shortcuts(context).find(|shortcut| shortcut.footer && shortcut.action == action)
        })
}

pub(crate) fn vertical_keys() -> String {
    GROUPS[0]
        .entries
        .iter()
        .filter(|shortcut| matches!(shortcut.action, Action::Up | Action::Down))
        .map(|shortcut| shortcut.key)
        .collect()
}

pub(crate) fn settings_change_keys() -> String {
    shortcuts(Context::Settings)
        .filter(|shortcut| matches!(shortcut.action, Action::Left | Action::Right))
        .map(|shortcut| shortcut.key)
        .collect()
}

pub fn action(context: Context, key: KeyEvent) -> Option<Action> {
    if key.kind == KeyEventKind::Release || !(key.modifiers - KeyModifiers::SHIFT).is_empty() {
        return None;
    }
    if context == Context::Search
        && let KeyCode::Char(ch) = key.code
        && !ch.is_control()
    {
        return Some(Action::Text(ch));
    }
    if matches!(context, Context::Screen(_) | Context::Views)
        && let KeyCode::Char(code) = key.code
        && let Some(&(_, _, view)) = VIEWS.iter().find(|(digit, _, _)| *digit == code)
    {
        return Some(Action::Switch(view));
    }
    shortcuts(context)
        .find(|shortcut| {
            shortcut.code == key.code
                && !(matches!(context, Context::Signal | Context::ResetSettings)
                    && shortcut.action == Action::Confirm
                    && key.kind != KeyEventKind::Press)
        })
        .map(|shortcut| shortcut.action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_follow_the_active_context() {
        let press = |context, code| action(context, KeyEvent::new(code, KeyModifiers::NONE));
        let overview = Context::Screen(View::Overview);
        assert_eq!(press(overview, KeyCode::Char('?')), Some(Action::Help));
        assert_eq!(press(overview, KeyCode::Char('q')), Some(Action::Quit));
        assert_eq!(press(overview, KeyCode::Esc), Some(Action::Back));
        assert_eq!(press(overview, KeyCode::Char('k')), Some(Action::Signal));
        assert_eq!(
            press(Context::Screen(View::Processes), KeyCode::Char('k')),
            Some(Action::Signal)
        );
        assert_eq!(press(Context::Screen(View::Cpu), KeyCode::Char('k')), None);
        assert_eq!(press(Context::Help, KeyCode::Char('q')), None);
        assert_eq!(press(Context::Help, KeyCode::Char('2')), None);
        assert_eq!(press(Context::Help, KeyCode::Esc), Some(Action::Back));
        assert_eq!(
            press(Context::Help, KeyCode::PageDown),
            Some(Action::PageDown)
        );
        assert_eq!(press(Context::Views, KeyCode::Enter), Some(Action::Open));
        assert_eq!(
            press(Context::Views, KeyCode::Char('5')),
            Some(Action::Switch(View::Network))
        );
        assert_eq!(
            press(Context::Screen(View::Disk), KeyCode::Esc),
            Some(Action::Back)
        );
        assert_eq!(press(Context::Screen(View::Memory), KeyCode::Down), None);
        for code in [
            KeyCode::F(1),
            KeyCode::F(10),
            KeyCode::Char('j'),
            KeyCode::Char('['),
            KeyCode::Char(']'),
            KeyCode::Char('a'),
        ] {
            assert_eq!(press(overview, code), None);
        }
        for ch in ['q', '7', 'k', '/', 's'] {
            assert_eq!(
                press(Context::Search, KeyCode::Char(ch)),
                Some(Action::Text(ch))
            );
        }
        assert_eq!(
            press(Context::Signal, KeyCode::Enter),
            Some(Action::Confirm)
        );
        assert_eq!(
            action(
                Context::Signal,
                KeyEvent::new_with_kind(KeyCode::Enter, KeyModifiers::NONE, KeyEventKind::Repeat),
            ),
            None
        );
        assert_eq!(
            action(
                overview,
                KeyEvent::new(KeyCode::Char('?'), KeyModifiers::SHIFT)
            ),
            Some(Action::Help)
        );
        assert_eq!(
            action(
                overview,
                KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)
            ),
            None
        );
    }
}
