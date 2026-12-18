use super::*;
use crate::metrics::Process;

pub(super) fn render_rows(
    colors: &Palette,
    frame: &mut Frame,
    mut area: Rect,
    state: &Overview,
    metrics: Option<&Snapshot>,
    ui: &ProcessUi,
) {
    if area.height == 0 {
        return;
    }
    if (ui.previous_query.is_some() || !ui.query.is_empty()) && area.height >= 2 {
        let suffix = if ui.previous_query.is_some() { "_" } else { "" };
        let width = usize::from(area.width).saturating_sub(8);
        let mut tail = String::new();
        let mut used = suffix.len();
        for ch in ui
            .query
            .chars()
            .rev()
            .take(width.saturating_sub(suffix.len()))
        {
            let mut utf8 = [0; 4];
            used += Span::raw(&*ch.encode_utf8(&mut utf8)).width();
            if used > width {
                break;
            }
            tail.push(ch);
        }
        let query: String = tail.chars().rev().collect();
        line(
            frame,
            area,
            area.y,
            vec![
                Span::styled("Search: ", colors.label()),
                detail(colors, format!("{query}{suffix}")),
            ],
        );
        area.y += 1;
        area.height -= 1;
    }
    if let Some(snapshot) = metrics {
        let rows = process_ui::items(ui, snapshot);
        if rows.len() == 0 {
            let message = if ui.query.trim().is_empty() {
                "No process data available."
            } else {
                "No matching processes."
            };
            line(frame, area, area.y, vec![detail(colors, message)]);
        } else {
            let total_bytes = snapshot.ram.map(|ram| ram.total_kib * 1024);
            process_table(
                colors,
                frame,
                area,
                state.selected.min(rows.len() - 1),
                ui,
                rows,
                total_bytes,
            );
        }
    } else {
        let message = "Waiting for metrics";
        frame.render_widget(Paragraph::new(message).wrap(Wrap { trim: true }), area);
    }
}

fn process_cell<'a>(
    colors: &Palette,
    process: &'a Process,
    column: usize,
    width: usize,
    total_bytes: Option<u64>,
) -> Cell<'a> {
    let bytes = |value: u64| match value {
        1..1024 => format!("{value}B"),
        _ => format_size(value / 1024),
    };
    let mut style = Style::default();
    let text = match column {
        0 => Some(format!("{:>width$}", process.id.pid)),
        1 => return Cell::from(process.user.as_deref().unwrap_or("—")),
        2 => {
            style = process
                .cpu_percent
                .map_or(colors.label().fg(colors.secondary), |value| {
                    Style::new().fg(COMPUTE_LOAD.color(colors, value))
                });
            process
                .cpu_percent
                .map(|value| format!("{value:>width$.1}"))
        }
        3 => {
            let percent = process
                .memory_bytes
                .zip(total_bytes)
                .filter(|&(_, total)| total > 0)
                .map(|(used, total)| used as f64 * 100.0 / total as f64);
            style = style.fg(percent.map_or(colors.secondary, |value| {
                MEMORY_LOAD.color_with_normal(colors, value, colors.foreground)
            }));
            percent.map(|value| format!("{value:>width$.1}"))
        }
        4 => process.memory_bytes.map(bytes),
        5 => process
            .disk_bytes
            .map(|[read, write]| format!("{}/{}", bytes(read), bytes(write))),
        6 => process.cpu_ns.map(format_cpu_time),
        _ => unreachable!("invalid process column"),
    };
    let text = match text {
        Some(text) if text.len() >= width => text,
        Some(text) => format!("{text:>width$}"),
        None => format!("{:>width$}", "—"),
    };
    Cell::from(text).style(style)
}

fn process_table<'a>(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    selected: usize,
    ui: &ProcessUi,
    rows: impl Iterator<Item = &'a Process>,
    total_bytes: Option<u64>,
) {
    let preferences = ui.preferences;
    let tree = ui.tree_active();
    let marker = area.width >= 18;
    let wide = area.width >= 100;
    let full = area.width >= 72;
    let count = usize::from(area.height.saturating_sub(1));
    if count == 0 {
        return;
    }
    let offset = selected.saturating_add(1).saturating_sub(count);
    let spacing = if wide { 2 } else { 1 };
    let widths = if wide {
        let boundaries = [0, 8, 19, 28, 36, 47, 58, 72];
        std::array::from_fn(|index| {
            let position = |i: usize| usize::from(area.width) * boundaries[i] / 100;
            position(index + 1) - position(index) - spacing
        })
    } else {
        [6, 7, 7, 8, 7, 11, 9]
    };
    let mut columns = vec![(0, "PID")];
    if area.width >= 50 {
        columns.push((1, "USER"));
    }
    if area.width >= 24 {
        columns.push((2, "CPU%"));
    }
    if area.width >= 34 {
        columns.push((3, "MEM%"));
    }
    if full {
        columns.extend([(4, "MEM"), (5, "IO R/W"), (6, "TIME+")]);
    }
    columns.retain(|(index, _)| preferences.visible(*index));
    let command_width = usize::from(area.width).saturating_sub(
        columns
            .iter()
            .map(|(index, _)| widths[*index] + spacing)
            .sum::<usize>()
            + if marker { 2 } else { 0 },
    );
    let command_label = if tree && command_width >= 13 {
        "TREE ←/→"
    } else if tree {
        "TREE"
    } else {
        "COMMAND"
    };
    let header = Row::new(
        columns
            .iter()
            .map(|(index, label)| {
                let arrow = preferences.arrow(*index);
                let style = if arrow.is_empty() {
                    colors.label()
                } else {
                    colors.value()
                };
                let label = match (*index, preferences.sort) {
                    (5, Sort::Read) => "IO R",
                    (5, Sort::Write) => "IO W",
                    _ => label,
                };
                let label = format!("{label}{arrow}");
                let text = if *index == 1 {
                    label
                } else {
                    format!("{:>width$}", label, width = widths[*index])
                };
                Cell::from(text).style(style)
            })
            .chain([
                Cell::from(format!("{command_label}{}", preferences.arrow(7))).style(
                    if preferences.sort == Sort::Command {
                        colors.value()
                    } else {
                        colors.label()
                    },
                ),
            ]),
    );

    let rows = rows.skip(offset).take(count).enumerate().map(|(i, p)| {
        let index = offset + i;
        let command = if tree && let Some(prefix) = ui.tree_prefix(index, command_width) {
            Cell::from(Line::from(vec![
                accent(prefix, colors.muted),
                Span::raw(p.command.as_str()),
            ]))
        } else {
            Cell::from(p.command.as_str())
        };
        let cells = columns
            .iter()
            .map(|&(column, _)| process_cell(colors, p, column, widths[column], total_bytes))
            .chain([command]);
        let style = if index == selected {
            Style::new().bg(colors.selection)
        } else if index % 2 == 1 {
            Style::new().bg(colors.process_stripe)
        } else {
            Style::default()
        };
        Row::new(cells).style(style)
    });

    let widths = columns
        .iter()
        .map(|(index, _)| Constraint::Length(widths[*index] as u16))
        .chain([Constraint::Fill(1)]);
    let mut selection =
        ratatui::widgets::TableState::default().with_selected(Some(selected - offset));
    frame.render_stateful_widget(
        Table::new(rows, widths)
            .highlight_symbol(if marker { "▸ " } else { "" })
            .header(header)
            .column_spacing(spacing as u16),
        area,
        &mut selection,
    );
}
