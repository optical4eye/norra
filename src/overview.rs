use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Cell, Clear, Paragraph, Row, Table, Wrap},
};

use crate::{
    history_chart::{HistoryChart, LoadMeter},
    interaction::{self, Context, GROUPS, Shortcut, VIEWS, View},
    metrics::{CoreKind, CpuTier, Gpu, Memory, MemoryPressure, Sensors, Snapshot, Throughput},
    process_ui::{self, Preferences, ProcessUi, Sort},
    settings::Display,
    theme::*,
};

mod cards;
use cards::*;
mod table;
use table::*;
mod footer;
pub use footer::help_scroll_limit;
use footer::{draw_footer, draw_footer_with, help};
mod devices;
mod process_menu;
mod settings_menu;
mod views;
pub use views::{Navigation, cpu_rows, device_choices};

fn cpu_tiers(metrics: Option<&Snapshot>) -> &[CpuTier] {
    metrics
        .and_then(|m| m.apple.as_ref())
        .map_or(&[], |hw| &hw.cpu_tiers)
}

fn core_labels(kind: CoreKind) -> (&'static str, &'static str) {
    match kind {
        CoreKind::Super => ("S-cores", "S"),
        CoreKind::Performance => ("P-cores", "P"),
        CoreKind::Efficiency => ("E-cores", "E"),
    }
}

pub struct Overview {
    pub gpu: bool,
    pub selected: usize,
    pub help: Option<usize>,
}

pub fn render_screen(
    frame: &mut Frame,
    state: &Overview,
    navigation: &Navigation,
    metrics: Option<&Snapshot>,
) {
    let colors = navigation.display.theme.palette();
    let area = frame.area();
    let context = navigation.context(state.help.is_some());
    if navigation.view == View::Overview {
        render_overview(colors, frame, state, metrics, context, navigation);
    } else {
        views::render(colors, frame, state, navigation, metrics, context);
    }
    if !context.fits(area.width, area.height) && !matches!(context, Context::Screen(_)) {
        frame.render_widget(Clear, area);
        frame.render_widget(Paragraph::new("Resize or Esc").style(colors.base()), area);
        return;
    }
    if !area.is_empty() {
        let status = if navigation.metrics_unavailable {
            let age = metrics
                .and_then(|m| m.sampled_at)
                .map_or(String::new(), |time| {
                    format!(" · last update {}s ago", time.elapsed().as_secs())
                });
            Some(accent(format!("Metrics unavailable{age}"), colors.warning))
        } else if matches!(context, Context::Screen(_)) {
            navigation
                .processes
                .notice
                .as_ref()
                .map(|(message, _)| accent(message.clone(), colors.primary))
        } else {
            None
        };
        if let Some(message) = status {
            let footer = row(area, area.bottom() - 1);
            frame.render_widget(Block::default().style(colors.base()), footer);
            line(frame, footer, footer.y, vec![message]);
        }
    }
    if area.width >= 16 && area.height >= 4 {
        if let Some(offset) = state.help {
            help(colors, frame, area, offset);
        } else if let Some(cursor) = navigation.menu {
            views::menu(colors, frame, area, navigation.view, cursor);
        } else if let Some(menu) = &navigation.settings {
            settings_menu::render(colors, frame, area, menu, navigation.display, state.gpu);
        } else if let Some(modal) = &navigation.processes.modal {
            process_menu::render(colors, frame, area, modal, &navigation.processes, metrics);
        }
    }
}

fn render_overview(
    colors: &Palette,
    frame: &mut Frame,
    state: &Overview,
    metrics: Option<&Snapshot>,
    context: Context,
    navigation: &Navigation,
) {
    let display = navigation.display;
    let processes = &navigation.processes;
    let area = frame.area();
    frame.render_widget(Block::default().style(display.base()), area);
    if area.width < 16 || area.height < 4 {
        if let Some(shortcut) = interaction::footer(context).last() {
            frame.render_widget(Paragraph::new(format!("Resize or {}", shortcut.key)), area);
        }
        return;
    }
    if area.width < 72 || area.height < 22 {
        compact(colors, frame, area, state, metrics, context, processes);
        return;
    }

    let inset = 1;
    let area = Rect::new(area.x + inset, area.y, area.width - 2 * inset, area.height);
    let footer = area.bottom() - 1;
    let header = area.y;
    let text_area = Rect::new(area.x + 1, area.y, area.width - 2, area.height);
    let mut title = vec![
        Span::styled("norra", colors.label()),
        accent("  ›  ", colors.muted),
        detail(colors, concat!("v", env!("CARGO_PKG_VERSION"))),
    ];
    let apple = metrics.and_then(|m| m.apple.as_ref());
    let chip = apple
        .and_then(|hardware| hardware.chip_name.as_deref())
        .or_else(|| metrics?.host_chip.as_deref());
    if let Some(chip) = chip {
        title.extend([
            accent("  ›  ", colors.muted),
            Span::styled(chip, Style::new().fg(colors.secondary)),
        ]);
    }
    let clock = navigation.clock.as_deref();
    let mut status = clock.unwrap_or_default().to_owned();
    if let Some(seconds) = apple
        .and_then(|hardware| hardware.uptime)
        .or_else(|| metrics?.uptime)
    {
        let days = seconds / 86_400;
        let hours = seconds / 3_600 % 24;
        let minutes = seconds / 60 % 60;
        let uptime = if days == 0 {
            format!("up {hours}h {minutes}m")
        } else {
            format!("up {days}d {hours}h {minutes}m")
        };
        status = if let Some(clock) = clock {
            format!("{uptime}  ·  {clock}")
        } else {
            uptime
        };
    }
    if title.iter().map(Span::width).sum::<usize>() + 2 + status.chars().count()
        <= usize::from(text_area.width)
    {
        right(frame, text_area, header, vec![detail(colors, status)]);
    }
    line(frame, text_area, header, title);
    horizontal(frame, text_area, header + 1, colors.separator);
    horizontal(frame, text_area, footer - 1, colors.separator);
    draw_footer(colors, frame, text_area, footer, context);

    let top_height = match area.height {
        36.. => 11,
        28.. => 8,
        _ => 5,
    };
    let resource_height = match area.height {
        28.. => 6,
        _ => 4,
    };
    let top = header + 2;
    let cpu_width = if display.cpu_cores {
        ((u32::from(area.width - 1) * 584 + 500) / 1000) as u16
    } else {
        area.width
    };
    let cpu = Rect::new(area.x, top, cpu_width, top_height);
    cpu_card(colors, frame, cpu, metrics, display);
    if display.cpu_cores {
        cores_card(
            colors,
            frame,
            Rect::new(cpu.right() + 1, top, area.width - cpu_width - 1, top_height),
            metrics,
        );
    }

    let mut cards = Vec::with_capacity(5);
    if state.gpu && display.gpu {
        cards.push((0, 246));
    }
    cards.push((1, 179));
    if metrics.is_none_or(|m| m.swap.is_some()) {
        cards.push((2, 157));
    }
    cards.extend([(3, 201), (4, 217)]);
    let available = area.width - (cards.len() - 1) as u16;
    let total: u16 = cards.iter().map(|(_, weight)| weight).sum();
    let resource_y = top + top_height + 1;
    let mut weight = 0;
    for (index, (kind, next_weight)) in cards.into_iter().enumerate() {
        let edge = |weight| {
            ((u32::from(available) * u32::from(weight) + u32::from(total) / 2) / u32::from(total))
                as u16
        };
        let start = edge(weight);
        weight += next_weight;
        let end = edge(weight);
        let body = card(
            colors,
            frame,
            Rect::new(
                area.x + start + index as u16,
                resource_y,
                end - start,
                resource_height,
            ),
            colors.panel,
        );
        match kind {
            0 => gpu_card(
                colors,
                frame,
                body,
                apple.map(|hardware| &hardware.gpu),
                display,
            ),
            1 | 2 => {
                let swap = kind == 2;
                let values = metrics
                    .and_then(|m| if swap { m.swap } else { m.ram })
                    .map(memory_values);
                memory_card(
                    colors,
                    frame,
                    body,
                    swap,
                    values,
                    metrics.and_then(Snapshot::memory_pressure),
                );
            }
            _ => {
                let disk = kind == 4;
                let traffic = metrics
                    .and_then(|m| {
                        if disk {
                            m.disk.active()
                        } else {
                            m.network.active()
                        }
                    })
                    .map(Traffic::from);
                throughput_card(colors, frame, body, disk, traffic);
            }
        }
    }

    let summary = resource_y + resource_height;
    let show_summary = area.height >= 28;
    if show_summary {
        let mut counts = vec![
            detail(colors, "Processes "),
            metrics.map_or_else(
                || detail(colors, "N/A"),
                |m| Span::styled(m.processes.len().to_string(), colors.value()),
            ),
        ];
        if let Some(tasks) = metrics.and_then(|m| m.task_counts.as_ref()) {
            let prefix = if tasks.partial { "≥" } else { "" };
            counts.extend([
                detail(colors, "    Threads "),
                Span::styled(format!("{prefix}{}", tasks.threads), colors.value()),
                detail(colors, "    Running "),
                Span::styled(format!("{prefix}{}", tasks.running), colors.value()),
            ]);
        }
        line(frame, text_area, summary + 1, counts);
        horizontal(frame, text_area, summary + 2, colors.separator);
    }
    let table_y = summary + if show_summary { 3 } else { 1 };
    let table = card(
        colors,
        frame,
        Rect::new(area.x, table_y, area.width, footer - 1 - table_y),
        colors.process_panel,
    );
    render_rows(colors, frame, table, state, metrics, processes);
}

fn compact(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    state: &Overview,
    metrics: Option<&Snapshot>,
    context: Context,
    processes: &ProcessUi,
) {
    let title = vec![Span::styled("norra", colors.label())];

    line(frame, area, area.y, title);
    let footer = area.bottom() - 1;
    let mut top = area.y + 1;
    if area.height >= 8 && area.width >= 19 {
        let (cpu, memory) = (
            metrics.and_then(|m| m.cpu_percent).map(f64::from),
            metrics.and_then(|m| m.ram).map(Memory::percent),
        );
        line(
            frame,
            area,
            top,
            vec![
                detail(colors, "CPU "),
                percent(colors, cpu, COMPUTE_LOAD, false),
                detail(colors, "  Mem "),
                percent(colors, memory.map(f64::from), MEMORY_LOAD, false),
            ],
        );
        top += 1;
    }
    render_rows(
        colors,
        frame,
        Rect::new(area.x, top, area.width, footer - top),
        state,
        metrics,
        processes,
    );
    draw_footer(colors, frame, area, footer, context);
}

fn card(colors: &Palette, frame: &mut Frame, area: Rect, color: Color) -> Rect {
    frame.render_widget(Block::default().style(colors.base().bg(color)), area);
    Rect::new(area.x + 1, area.y, area.width - 2, area.height)
}

fn heading(colors: &Palette, label: &'static str) -> Vec<Span<'static>> {
    vec![
        Span::styled("▍ ", colors.value()),
        Span::styled(label, colors.label()),
    ]
}

fn percent(
    colors: &Palette,
    value: Option<f64>,
    thresholds: LoadThresholds,
    precise: bool,
) -> Span<'static> {
    value.map_or_else(
        || detail(colors, "N/A"),
        |value| {
            let precision = usize::from(precise);
            Span::styled(
                format!("{value:.precision$}%"),
                colors.label().fg(thresholds.color(colors, value)),
            )
        },
    )
}

fn right(frame: &mut Frame, area: Rect, y: u16, spans: Vec<Span<'_>>) {
    frame.render_widget(
        Paragraph::new(Line::from(spans)).alignment(Alignment::Right),
        row(area, y),
    );
}

fn format_rate(bytes: u64, wide: bool) -> String {
    let (unit, divisor) = match bytes {
        1_000_000_000_000_000_000.. => ("E", 1_000_000_000_000_000_000),
        1_000_000_000_000_000.. => ("P", 1_000_000_000_000_000),
        1_000_000_000_000.. => ("T", 1_000_000_000_000),
        1_000_000_000.. => ("G", 1_000_000_000),
        1_000_000.. => ("M", 1_000_000),
        1_000.. => ("K", 1_000),
        _ => ("", 1),
    };
    if wide && !bytes.is_multiple_of(divisor) {
        format!("{:.1} {unit}B/s", bytes as f64 / divisor as f64)
    } else if wide {
        format!("{} {unit}B/s", bytes / divisor)
    } else {
        format!("{}{unit}", bytes / divisor)
    }
}

fn format_cpu_time(ns: u64) -> String {
    let seconds = ns / 1_000_000_000;
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn format_size(kib: u64) -> String {
    let (unit, divisor) = match kib {
        1_048_576.. => ("G", 1_048_576),
        1024.. => ("M", 1024),
        0 => return "0".to_string(),
        _ => ("K", 1),
    };
    if kib.is_multiple_of(divisor) {
        format!("{}{unit}", kib / divisor)
    } else {
        format!("{:.1}{unit}", kib as f64 / divisor as f64)
    }
}

fn row(area: Rect, y: u16) -> Rect {
    Rect::new(area.x, y, area.width, 1)
}

fn line(frame: &mut Frame, area: Rect, y: u16, spans: Vec<Span<'_>>) {
    frame.render_widget(Paragraph::new(Line::from(spans)), row(area, y));
}

fn detail(colors: &Palette, text: impl Into<std::borrow::Cow<'static, str>>) -> Span<'static> {
    accent(text, colors.secondary)
}

fn accent(text: impl Into<std::borrow::Cow<'static, str>>, color: Color) -> Span<'static> {
    Span::styled(text, Style::new().fg(color))
}

fn horizontal(frame: &mut Frame, area: Rect, y: u16, color: Color) {
    for x in area.left()..area.right() {
        frame.buffer_mut()[(x, y)].set_symbol("─").set_fg(color);
    }
}
