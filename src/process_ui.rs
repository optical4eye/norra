mod tree;
use std::{cell::RefCell, cmp::Ordering, fmt::Write, rc::Rc, time::Instant};

use crate::metrics::{Process, ProcessDetails, ProcessId, Snapshot};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Cpu,
    MemPercent,
    Memory,
    Pid,
    User,
    Read,
    Write,
    Time,
    Command,
}

impl Sort {
    pub const ALL: [Self; 9] = [
        Self::Cpu,
        Self::MemPercent,
        Self::Memory,
        Self::Pid,
        Self::User,
        Self::Read,
        Self::Write,
        Self::Time,
        Self::Command,
    ];
    pub fn label(self) -> &'static str {
        [
            "CPU%",
            "MEM%",
            "Memory",
            "PID",
            "User",
            "I/O Read",
            "I/O Write",
            "CPU Time",
            "Command",
        ][self as usize]
    }
}

pub const COLUMNS: [&str; 8] = [
    "PID", "User", "CPU%", "MEM%", "MEM", "IO R/W", "TIME+", "Command",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Preferences {
    pub sort: Sort,
    pub descending: bool,
    pub columns: [bool; 8],
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            sort: Sort::Cpu,
            descending: true,
            columns: [true; 8],
        }
    }
}

impl Preferences {
    pub fn visible(self, column: usize) -> bool {
        column == 0 || column == 7 || self.columns[column]
    }

    pub fn arrow(self, column: usize) -> &'static str {
        let active = match self.sort {
            Sort::Pid => 0,
            Sort::User => 1,
            Sort::Cpu => 2,
            Sort::MemPercent => 3,
            Sort::Memory => 4,
            Sort::Read | Sort::Write => 5,
            Sort::Time => 6,
            Sort::Command => 7,
        };
        if active != column {
            ""
        } else if self.descending {
            "▼"
        } else {
            "▲"
        }
    }
}

pub enum Modal {
    Sort {
        cursor: usize,
        descending: bool,
    },
    Columns(usize),
    Details {
        target: Target,
        details: ProcessDetails,
    },
    Signal {
        target: Target,
        force: bool,
    },
    Message(String),
}

#[derive(Clone)]
pub struct Target {
    pub id: ProcessId,
    pub command: String,
    pub user: Option<String>,
}

#[derive(Default)]
pub struct ProcessUi {
    pub query: String,
    pub notice: Option<(String, std::time::Instant)>,
    pub previous_query: Option<String>,
    pub modal: Option<Modal>,
    pub preferences: Preferences,
    tree_mode: bool,
    cache: RefCell<RowCache>,
}

impl ProcessUi {
    pub fn toggle_tree(&mut self) {
        self.tree_mode = !self.tree_mode;
        self.cache.get_mut().sample = None;
    }

    pub fn tree_active(&self) -> bool {
        self.tree_mode && self.query.trim().is_empty()
    }

    pub fn direct_order(&self) -> bool {
        !self.tree_mode
            && self.query.trim().is_empty()
            && self.preferences.sort == Sort::Cpu
            && self.preferences.descending
    }

    pub fn set_expanded(&mut self, snapshot: &Snapshot, selected: usize, expand: bool) {
        if !self.tree_active() {
            return;
        }
        let Some(process) = items(self, snapshot).nth(selected) else {
            return;
        };
        let cache = self.cache.get_mut();
        let Some(tree) = cache.tree.as_mut() else {
            return;
        };
        if tree.branches[selected].expanded == Some(!expand) {
            if expand {
                tree.collapsed.remove(&process.id);
            } else {
                tree.collapsed.insert(process.id);
            }
            cache.sample = None;
        }
    }

    pub(crate) fn tree_prefix(&self, index: usize, width: usize) -> Option<String> {
        let branch = *self.cache.borrow().tree.as_ref()?.branches.get(index)?;
        let marker = match branch.expanded {
            Some(true) => "▾ ",
            Some(false) => "▸ ",
            None if branch.has_sibling => "├ ",
            None if branch.depth > 0 => "└ ",
            None => "  ",
        };
        let indent = (branch.depth * 2).min(width.saturating_sub(7));
        Some(format!("{:indent$}{marker}", ""))
    }
}

impl Process {
    pub fn target(&self) -> Target {
        Target {
            id: self.id,
            command: self.command.clone(),
            user: self.user.clone(),
        }
    }
}
pub fn source(metrics: Option<&Snapshot>) -> impl Iterator<Item = &Process> {
    metrics.into_iter().flat_map(|m| &m.processes)
}

#[derive(Default)]
struct RowCache {
    sample: Option<Instant>,
    count: usize,
    sort: Sort,
    descending: bool,
    query: String,
    indices: Rc<Vec<usize>>,
    commands: Vec<String>,
    tree: Option<tree::Tree>,
}

impl RowCache {
    fn indices(&mut self, ui: &ProcessUi, snapshot: &Snapshot) -> Rc<Vec<usize>> {
        let processes = &snapshot.processes;
        let prefs = ui.preferences;
        let query = ui.query.trim();
        // Live snapshots are immutable. Untimestamped snapshots have no stable identity.
        let same_sample = snapshot.sampled_at.is_some()
            && self.sample == snapshot.sampled_at
            && self.count == processes.len();
        if same_sample
            && self.query == query
            && self.sort == prefs.sort
            && self.descending == prefs.descending
        {
            return Rc::clone(&self.indices);
        }

        self.sample = snapshot.sampled_at;
        self.count = processes.len();
        self.sort = prefs.sort;
        self.descending = prefs.descending;
        self.query.clear();
        self.query.push_str(query);

        let query = query.to_lowercase();
        let numeric = !query.is_empty() && query.bytes().all(|b| b.is_ascii_digit());
        let mut scratch = String::new();
        let indices = Rc::make_mut(&mut self.indices);
        indices.clear();
        let prepare_commands =
            prefs.sort == Sort::Command && (!same_sample || self.commands.is_empty());
        if prepare_commands {
            self.commands.resize_with(processes.len(), String::new);
        } else if !same_sample {
            self.commands.clear();
        }
        for (index, process) in processes.iter().enumerate() {
            let matches_command = if prefs.sort == Sort::Command {
                let key = &mut self.commands[index];
                if prepare_commands {
                    lowercase_into(key, &process.command);
                }
                key.contains(&query)
            } else {
                contains_lowercase(&process.command, &query)
            };
            if matches_command
                || process
                    .user
                    .as_deref()
                    .is_some_and(|user| contains_lowercase(user, &query))
                || (numeric && {
                    scratch.clear();
                    write!(scratch, "{}", process.id.pid).unwrap();
                    scratch.contains(&query)
                })
            {
                indices.push(index);
            }
        }
        if prefs.sort != Sort::Cpu || !prefs.descending {
            sort_indices(indices, processes, &self.commands, prefs);
        }
        if ui.tree_active() {
            self.tree.get_or_insert_default().layout(processes, indices);
        }
        Rc::clone(&self.indices)
    }
}

fn lowercase_into(out: &mut String, text: &str) {
    if text.is_ascii() {
        out.clear();
        out.push_str(text);
        out.make_ascii_lowercase();
    } else {
        *out = text.to_lowercase();
    }
}

fn contains_lowercase(text: &str, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    if text.is_ascii() {
        text.as_bytes()
            .windows(query.len())
            .any(|part| part.eq_ignore_ascii_case(query.as_bytes()))
    } else {
        text.to_lowercase().contains(query)
    }
}

pub fn items<'a>(
    ui: &ProcessUi,
    snapshot: &'a Snapshot,
) -> impl ExactSizeIterator<Item = &'a Process> + use<'a> {
    let direct = ui.direct_order();
    let indices = (!direct).then(|| ui.cache.borrow_mut().indices(ui, snapshot));
    let processes = &snapshot.processes;
    let len = indices.as_ref().map_or(processes.len(), |rows| rows.len());
    (0..len).map(move |i| &processes[indices.as_ref().map_or(i, |rows| rows[i])])
}

fn sort_indices(
    list: &mut [usize],
    processes: &[Process],
    commands: &[String],
    prefs: Preferences,
) {
    let order = |a, b| {
        if prefs.descending {
            Ordering::reverse(Ord::cmp(&a, &b))
        } else {
            Ord::cmp(&a, &b)
        }
    };
    list.sort_unstable_by(|&left, &right| {
        let (a, b) = (&processes[left], &processes[right]);
        let ordering = match prefs.sort {
            Sort::Cpu => compare(
                a.cpu_percent.map(f64::to_bits),
                b.cpu_percent.map(f64::to_bits),
                prefs.descending,
            ),
            Sort::Memory | Sort::MemPercent => {
                compare(a.memory_bytes, b.memory_bytes, prefs.descending)
            }
            Sort::Pid => order(a.id.pid, b.id.pid),
            Sort::User => compare(a.user.as_deref(), b.user.as_deref(), prefs.descending),
            Sort::Read => compare(
                a.disk_bytes.map(|io| io[0]),
                b.disk_bytes.map(|io| io[0]),
                prefs.descending,
            ),
            Sort::Write => compare(
                a.disk_bytes.map(|io| io[1]),
                b.disk_bytes.map(|io| io[1]),
                prefs.descending,
            ),
            Sort::Time => compare(a.cpu_ns, b.cpu_ns, prefs.descending),
            Sort::Command if prefs.descending => commands[right].cmp(&commands[left]),
            Sort::Command => commands[left].cmp(&commands[right]),
        };
        ordering.then(a.id.cmp(&b.id))
    });
}

fn compare<T: Ord>(a: Option<T>, b: Option<T>, descending: bool) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) if descending => b.cmp(&a),
        (Some(a), Some(b)) => a.cmp(&b),
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (None, None) => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn snapshot() -> Snapshot {
        let processes = [(31, "Beta"), (20, "alpha"), (12, "ALPHA"), (43, "Тест")]
            .into_iter()
            .map(|(pid, name)| Process {
                parent_pid: 0,
                id: ProcessId { pid, started: 1 },
                command: name.to_owned(),
                user: (pid == 31).then(|| "Admin".to_owned()),
                cpu_ns: None,
                cpu_percent: None,
                memory_bytes: None,
                disk_bytes: None,
            })
            .collect();
        Snapshot {
            sampled_at: Some(Instant::now()),
            processes,
            ..Default::default()
        }
    }

    fn pids(ui: &ProcessUi, snapshot: &Snapshot) -> Vec<u32> {
        items(ui, snapshot).map(|p| p.id.pid).collect()
    }

    #[test]
    fn tree_sorts_siblings_and_search_reaches_collapsed_descendants() {
        let mut data = snapshot();
        data.processes[0].parent_pid = 20;
        data.processes[2].parent_pid = 20;
        data.processes[3].parent_pid = 31;
        let mut ui = ProcessUi::default();
        ui.toggle_tree();
        assert_eq!(pids(&ui, &data), [20, 31, 43, 12]);
        let cached = Rc::clone(&ui.cache.borrow().indices);
        assert_eq!(pids(&ui, &data), [20, 31, 43, 12]);
        assert!(Rc::ptr_eq(&cached, &ui.cache.borrow().indices));
        ui.set_expanded(&data, 1, false);
        assert_eq!(pids(&ui, &data), [20, 31, 12]);
        ui.set_expanded(&data, 0, false);
        assert_eq!(pids(&ui, &data), [20]);
        ui.query = "Тест".into();
        assert_eq!(pids(&ui, &data), [43]);
        ui.query.clear();
        ui.set_expanded(&data, 0, true);
        ui.preferences.sort = Sort::Pid;
        ui.preferences.descending = false;
        assert_eq!(pids(&ui, &data), [20, 12, 31]);
        ui.set_expanded(&data, 2, true);
        assert_eq!(pids(&ui, &data), [20, 12, 31, 43]);
        ui.toggle_tree();
        assert_eq!(pids(&ui, &data), [12, 20, 31, 43]);
    }

    #[test]
    fn tree_handles_missing_parents_cycles_and_pid_reuse() {
        let mut data = snapshot();
        let mut ui = ProcessUi::default();
        ui.toggle_tree();
        data.processes[0].parent_pid = 20;
        data.processes[1].parent_pid = 31;
        data.processes[2].parent_pid = 999;
        data.processes[3].parent_pid = 43;
        let mut all = pids(&ui, &data);
        all.sort_unstable();
        assert_eq!(all, [12, 20, 31, 43]);
        data.processes[1].parent_pid = 0;
        data.sampled_at = None;
        ui.set_expanded(&data, 0, false);
        assert_eq!(pids(&ui, &data), [20, 12, 43]);
        data.processes[1].id.started = 2;
        assert_eq!(pids(&ui, &data), [31, 20, 12, 43]);
        data.processes[0].id.started = 3;
        assert_eq!(pids(&ui, &data), [20, 31, 12, 43]);
    }

    #[test]
    fn search_matches_command_user_and_pid() {
        let snapshot = snapshot();
        let mut ui = ProcessUi::default();
        for (query, expected) in [
            ("  AlP ", vec![20, 12]),
            ("ТЕс", vec![43]),
            ("aDm", vec![31]),
            ("1", vec![31, 12]),
            ("missing", vec![]),
            (" ", vec![31, 20, 12, 43]),
        ] {
            ui.query = query.into();
            assert_eq!(pids(&ui, &snapshot), expected);
        }
    }

    #[test]
    fn redraw_reuses_indices_until_order_query_or_sample_changes() {
        let mut snapshot = snapshot();
        let mut ui = ProcessUi::default();
        ui.preferences.sort = Sort::Command;
        assert_eq!(pids(&ui, &snapshot), [43, 31, 12, 20]);
        let cached = Rc::clone(&ui.cache.borrow().indices);
        ui.preferences.columns[2] = false;
        assert_eq!(pids(&ui, &snapshot), [43, 31, 12, 20]);
        assert!(Rc::ptr_eq(&cached, &ui.cache.borrow().indices));

        ui.preferences.descending = false;
        assert_eq!(pids(&ui, &snapshot), [12, 20, 31, 43]);
        ui.query = "alpha".into();
        assert_eq!(pids(&ui, &snapshot), [12, 20]);
        snapshot.sampled_at = snapshot.sampled_at.map(|t| t + Duration::from_secs(1));
        snapshot.processes[2].command = "other".into();
        assert_eq!(pids(&ui, &snapshot), [20]);
        ui.preferences.sort = Sort::Pid;
        ui.query.clear();
        assert_eq!(pids(&ui, &snapshot), [12, 20, 31, 43]);
    }

    #[test]
    fn cached_rows_track_process_replacement_and_removal() {
        let mut data = snapshot();
        let mut ui = ProcessUi::default();
        ui.preferences.sort = Sort::Command;
        ui.query = "alpha".into();
        assert_eq!(pids(&ui, &data), [12, 20]);
        data.processes.remove(2);
        assert_eq!(pids(&ui, &data), [20]);
        data.processes[1].id.started += 1;
        data.processes[1].command = "new".into();
        data.processes[0].command = "Alpha".into();
        data.sampled_at = data.sampled_at.map(|t| t + Duration::from_secs(1));
        assert_eq!(pids(&ui, &data), [31]);
        data.sampled_at = None;
        data.processes[0].command.clear();
        assert_eq!(items(&ui, &data).len(), 0);
    }
}
