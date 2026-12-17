use super::*;
use crate::{
    metrics::ProcessDetails,
    process_ui::{COLUMNS, Modal, Target},
};

pub(super) fn render(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    modal: &Modal,
    ui: &ProcessUi,
    metrics: Option<&Snapshot>,
) {
    let (title, rows, selected) = match modal {
        Modal::Sort { cursor, descending } => (
            "Sort by",
            Sort::ALL
                .into_iter()
                .enumerate()
                .map(|(index, sort)| {
                    let arrow = if index == *cursor {
                        if *descending { " ↓" } else { " ↑" }
                    } else {
                        ""
                    };
                    format!("{}{arrow}", sort.label())
                })
                .chain(["← Ascending   → Descending".to_owned()])
                .collect(),
            Some(*cursor),
        ),
        Modal::Columns(cursor) => (
            "Process columns",
            COLUMNS
                .into_iter()
                .enumerate()
                .map(|(index, name)| {
                    let status = if index == 0 || index == 7 {
                        "Always"
                    } else if ui.preferences.visible(index) {
                        "On"
                    } else {
                        "Off"
                    };
                    format!("{name:<14} {status}")
                })
                .collect(),
            Some(*cursor),
        ),
        Modal::Details {
            target,
            details: native,
        } => ("Process details", details(target, native, metrics), None),
        Modal::Signal { target, force } => (
            "Send signal",
            vec![
                format!("PID: {}", target.id.pid),
                format!("Process: {}", target.command),
                format!("User: {}", target.user.as_deref().unwrap_or("Unknown")),
                "SIGTERM    Request termination".to_string(),
                "SIGKILL    Force termination".to_string(),
                if *force {
                    "Unsaved work may be lost."
                } else {
                    "↑ ↓ Select signal"
                }
                .to_owned(),
            ],
            Some(3 + usize::from(*force)),
        ),
        Modal::Message(message) => {
            let width = area.width.min(64);
            let paragraph = Paragraph::new(message.as_str())
                .style(colors.base().bg(colors.panel))
                .wrap(Wrap { trim: true });
            let height = (Span::raw(message.as_str())
                .width()
                .div_ceil(usize::from(width - 2))
                + 2)
            .min(usize::from(area.height - 1)) as u16;
            let popup = Rect::new(
                area.x + (area.width - width) / 2,
                area.y + (area.height - 1 - height) / 2,
                width,
                height,
            );
            frame.render_widget(Clear, popup);
            let body = card(colors, frame, popup, colors.panel);
            line(frame, body, body.y, vec![accent("Error", colors.peak)]);
            frame.render_widget(
                paragraph,
                Rect::new(body.x, body.y + 1, body.width, body.height - 1),
            );
            return;
        }
    };
    let width = area.width.min(54);
    let height = area.height.saturating_sub(1).min(rows.len() as u16 + 1);
    if width < 10 || height < 2 {
        return;
    }
    let popup = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - 1 - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, popup);
    let body = card(colors, frame, popup, colors.panel);
    line(
        frame,
        body,
        body.y,
        vec![Span::styled(title, colors.label())],
    );
    let visible = usize::from(height - 1);
    let start = selected.map_or(0, |index| (index + 1).saturating_sub(visible));
    for (index, text) in rows.into_iter().enumerate().skip(start).take(visible) {
        let y = body.y + 1 + (index - start) as u16;
        if Some(index) == selected {
            frame.render_widget(
                Block::default().style(colors.base().bg(colors.selection)),
                row(body, y),
            );
        }
        let danger = matches!(modal, Modal::Signal { force: true, .. }) && index >= 4;
        let marker = if selected == Some(index) {
            "▸ "
        } else {
            "  "
        };
        let prefix = if selected.is_some() { marker } else { "" };
        line(
            frame,
            body,
            y,
            vec![accent(
                format!("{prefix}{text}"),
                if danger {
                    colors.peak
                } else {
                    colors.foreground
                },
            )],
        );
    }
}

fn details(target: &Target, native: &ProcessDetails, metrics: Option<&Snapshot>) -> Vec<String> {
    let mut lines = vec![
        format!("PID: {}", target.id.pid),
        format!("Command: {}", target.command),
    ];
    let Some(item) = process_ui::source(metrics).find(|item| item.id == target.id) else {
        lines.push("Process exited".to_owned());
        return lines;
    };
    let mut add = |name, value: Option<String>| {
        if let Some(value) = value {
            lines.push(format!("{name}: {value}"));
        }
    };
    add("PPID", native.parent.map(|value| value.to_string()));
    add("User", item.user.clone());
    add(
        "CPU usage",
        item.cpu_percent.map(|value| format!("{value:.1}%")),
    );
    add(
        "Memory",
        item.memory_bytes.map(|value| format_size(value / 1024)),
    );
    add(
        "CPU time",
        item.cpu_ns.map(|ns| {
            let seconds = ns / 1_000_000_000;
            format!(
                "{}:{:02}:{:02}",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60
            )
        }),
    );
    add("Threads", native.threads.map(|value| value.to_string()));
    add("State", native.state.map(str::to_owned));
    add(
        "Disk I/O",
        item.disk_bytes.map(|[read, write]| {
            format!(
                "{} / {}",
                format_size(read / 1024),
                format_size(write / 1024)
            )
        }),
    );
    add("Started", native.started_unix.and_then(utc));
    lines
}

fn utc(seconds: u64) -> Option<String> {
    let days = i64::try_from(seconds / 86_400).ok()?.checked_add(719_468)?;
    // Convert days since the epoch into Gregorian calendar components.
    let era = days / 146_097;
    let day = days % 146_097;
    let year_of_era = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let date = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year + i64::from(month <= 2);
    Some(format!(
        "{year:04}-{month:02}-{date:02} {:02}:{:02}:{:02} UTC",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    ))
}
