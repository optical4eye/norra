use super::*;
pub(super) fn settings_action(
    action: Action,
    navigation: &mut Navigation,
    gpu_allowed: bool,
) -> bool {
    let Some(menu) = &mut navigation.settings else {
        return false;
    };
    if menu.confirm_reset {
        match action {
            Action::Confirm => {
                navigation.display = Default::default();
                menu.confirm_reset = false;
                return true;
            }
            Action::Back => menu.confirm_reset = false,
            _ => {}
        }
    } else {
        match action {
            Action::Back => navigation.settings = None,
            Action::Confirm | Action::Left | Action::Right => {
                let setting = Setting::ALL[menu.cursor];
                if setting == Setting::Reset {
                    menu.confirm_reset = action == Action::Confirm;
                } else if setting != Setting::Gpu || gpu_allowed {
                    setting.change(&mut navigation.display, action != Action::Left);
                }
            }
            action => {
                if let Some(cursor) = move_selection(action, menu.cursor, Setting::ALL.len() - 1) {
                    menu.cursor = if !gpu_allowed && Setting::ALL[cursor] == Setting::Gpu {
                        if cursor > menu.cursor {
                            cursor + 1
                        } else {
                            cursor - 1
                        }
                    } else {
                        cursor
                    };
                }
            }
        }
    }
    false
}

pub(super) fn selected_id(
    ui: &ProcessUi,
    state: &Overview,
    snapshot: &Snapshot,
) -> Option<ProcessId> {
    process_ui::items(ui, snapshot)
        .nth(state.selected)
        .map(|item| item.id)
}

pub(super) fn restore_selection(
    state: &mut Overview,
    ui: &ProcessUi,
    snapshot: &Snapshot,
    id: Option<ProcessId>,
    follow: &mut bool,
) {
    let index = id.and_then(|id| process_ui::items(ui, snapshot).position(|item| item.id == id));
    state.selected = index.unwrap_or_default();
    *follow = index.is_some();
}

pub(super) fn process_action(
    action: Action,
    state: &mut Overview,
    ui: &mut ProcessUi,
    snapshot: &Snapshot,
    follow: &mut bool,
) {
    if ui.previous_query.is_some() {
        let id = selected_id(ui, state, snapshot).filter(|_| *follow);
        match action {
            Action::Text(ch) if ui.query.chars().count() < 256 => ui.query.push(ch),
            Action::Erase => {
                ui.query.pop();
            }
            Action::Confirm => ui.previous_query = None,
            Action::Back => ui.query = ui.previous_query.take().unwrap_or_default(),
            _ => return,
        }
        restore_selection(state, ui, snapshot, id, follow);
        return;
    }
    if let Some(mut modal) = ui.modal.take() {
        if action == Action::Back {
            return;
        }
        let mut close = false;
        match &mut modal {
            Modal::Sort { cursor, descending } => match action {
                Action::Confirm => {
                    let id = selected_id(ui, state, snapshot);
                    ui.preferences.sort = Sort::ALL[*cursor];
                    ui.preferences.descending = *descending;
                    restore_selection(state, ui, snapshot, id, follow);
                    close = true;
                }
                Action::Left => *descending = false,
                Action::Right => *descending = true,
                _ => {
                    if let Some(next) = move_selection(action, *cursor, Sort::ALL.len() - 1) {
                        *cursor = next;
                    }
                }
            },
            Modal::Columns(cursor) => {
                if action == Action::Confirm && *cursor > 0 && *cursor < COLUMNS.len() - 1 {
                    ui.preferences.columns[*cursor] ^= true;
                } else if let Some(next) = move_selection(action, *cursor, COLUMNS.len() - 1) {
                    *cursor = next.clamp(1, COLUMNS.len() - 2);
                }
            }
            Modal::Signal { target, force } => match action {
                Action::Up | Action::First => *force = false,
                Action::Down | Action::Last => *force = true,
                Action::Confirm => {
                    let signal = if *force {
                        ProcessSignal::Kill
                    } else {
                        ProcessSignal::Term
                    };
                    match metrics::send_signal(target.id, signal) {
                        Ok(()) => {
                            ui.notice = Some((
                                format!("{} sent to PID {}", signal.label(), target.id.pid),
                                std::time::Instant::now(),
                            ))
                        }
                        Err(error) => {
                            ui.modal = Some(Modal::Message(format!("Signal failed: {error}")))
                        }
                    }
                    return;
                }
                _ => {}
            },
            Modal::Details { .. } | Modal::Message(_) => {}
        }
        if !close {
            ui.modal = Some(modal);
        }
        return;
    }
    match action {
        Action::Tree => {
            let id = selected_id(ui, state, snapshot);
            ui.toggle_tree();
            restore_selection(state, ui, snapshot, id, follow);
        }
        Action::Left | Action::Right => {
            ui.set_expanded(snapshot, state.selected, action == Action::Right);
        }
        Action::Search => ui.previous_query = Some(ui.query.clone()),
        Action::Sort => {
            ui.modal = Some(Modal::Sort {
                cursor: ui.preferences.sort as usize,
                descending: ui.preferences.descending,
            })
        }
        Action::Columns => ui.modal = Some(Modal::Columns(1)),
        Action::Details | Action::Signal => {
            if let Some(item) = process_ui::items(ui, snapshot).nth(state.selected) {
                let target = item.target();
                ui.modal = Some(if action == Action::Details {
                    let details = metrics::process_details(target.id).unwrap_or_default();
                    Modal::Details { target, details }
                } else {
                    Modal::Signal {
                        target,
                        force: false,
                    }
                });
            }
        }
        Action::Back => {
            let id = selected_id(ui, state, snapshot).filter(|_| *follow);
            ui.query.clear();
            restore_selection(state, ui, snapshot, id, follow);
        }
        _ => {}
    }
}

pub(super) fn move_selection(action: Action, selected: usize, last: usize) -> Option<usize> {
    match action {
        Action::Up => Some(selected.saturating_sub(1)),
        Action::Down => Some((selected + 1).min(last)),
        Action::PageUp => Some(selected.saturating_sub(5)),
        Action::PageDown => Some((selected + 5).min(last)),
        Action::First => Some(0),
        Action::Last => Some(last),
        _ => None,
    }
}

pub(super) fn selection_after_refresh(
    followed_row: Option<usize>,
    previous: &[Process],
    current: &[Process],
) -> usize {
    let Some(row) = followed_row else {
        return 0;
    };
    previous
        .get(row)
        .and_then(|process| {
            current
                .iter()
                .position(|candidate| candidate.id == process.id)
        })
        .unwrap_or_default()
}
