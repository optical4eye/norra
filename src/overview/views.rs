use super::*;
use crate::{interaction::View, metrics::Throughputs};

#[derive(Default)]
pub struct Navigation {
    pub clock: Option<String>,
    pub metrics_unavailable: bool,
    pub view: View,
    pub menu: Option<usize>,
    pub cpu_offset: usize,
    pub network: Option<String>,
    pub disk: Option<String>,
    pub processes: crate::process_ui::ProcessUi,
    pub display: Display,
    pub settings: Option<crate::settings::Menu>,
}

impl Navigation {
    pub fn context(&self, help: bool) -> Context {
        if help {
            Context::Help
        } else if self.menu.is_some() {
            Context::Views
        } else if let Some(settings) = &self.settings {
            if settings.confirm_reset {
                Context::ResetSettings
            } else {
                Context::Settings
            }
        } else if self.processes.previous_query.is_some() {
            Context::Search
        } else if let Some(modal) = &self.processes.modal {
            use crate::process_ui::Modal;
            match modal {
                Modal::Sort { .. } => Context::Sort,
                Modal::Columns(_) => Context::Columns,
                Modal::Signal { .. } => Context::Signal,
                Modal::Details { .. } | Modal::Message(_) => Context::Details,
            }
        } else {
            Context::Screen(self.view)
        }
    }
}

pub(super) fn devices(view: View, metrics: Option<&Snapshot>) -> Option<&Throughputs> {
    let metrics = metrics?;
    match view {
        View::Network => Some(&metrics.network),
        View::Disk => Some(&metrics.disk),
        _ => None,
    }
}

pub fn device_choices(view: View, metrics: Option<&Snapshot>) -> Vec<Option<&str>> {
    let Some(devices) = devices(view, metrics) else {
        return vec![None];
    };
    std::iter::once(None)
        .chain(
            devices
                .devices
                .iter()
                .map(|device| Some(device.device.as_str())),
        )
        .collect()
}

fn history_span(nav: &Navigation, m: &Snapshot) -> Option<String> {
    let count = match nav.view {
        View::Cpu => m.cpu_history.len(),
        View::Memory => m.memory_history.len(),
        View::Gpu if nav.display.gpu => m.apple.as_ref()?.gpu.history.len(),
        View::Network | View::Disk => {
            let devices = devices(nav.view, Some(m))?;
            let preferred = if nav.view == View::Disk {
                &nav.disk
            } else {
                &nav.network
            };
            devices
                .devices
                .iter()
                .find(|d| Some(&d.device) == preferred.as_ref())
                .or(devices.all.as_ref())?
                .history[0]
                .len()
        }
        _ => return None,
    };
    let times = &m.sample_times;
    let n = count.min(times.len());
    if n < 2 {
        return None;
    }
    let duration = times
        .last()?
        .saturating_duration_since(times[times.len() - n]);
    let secs = duration.as_secs_f64().round() as u64;
    Some(if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m {:02}s", secs / 60, secs % 60)
    })
}

pub(super) fn render(
    colors: &Palette,
    frame: &mut Frame,
    state: &Overview,
    navigation: &Navigation,
    metrics: Option<&Snapshot>,
    context: Context,
) {
    let area = frame.area();
    let display = navigation.display;
    frame.render_widget(Block::default().style(display.base()), area);
    if area.is_empty() {
        return;
    }
    if area.width < 32
        || area.height < 8
        || (matches!(navigation.view, View::Network | View::Disk)
            && (area.width < 38 || area.height < 12))
    {
        compact::specialized(colors, frame, state, metrics, context, navigation);
        return;
    }
    let inset = 1;
    let area = Rect::new(area.x + inset, area.y, area.width - 2 * inset, area.height);
    let mut title = vec![Span::styled("norra", colors.label())];

    title.extend([
        accent("  ›  ", colors.muted),
        detail(colors, navigation.view.label()),
    ]);
    if (navigation.view != View::Gpu || state.gpu)
        && let Some(span) = metrics.and_then(|m| history_span(navigation, m))
    {
        let text = format!("Last {span}");
        if area.width as usize >= text.len() + title.iter().map(Span::width).sum::<usize>() + 2 {
            right(frame, area, area.y, vec![accent(text, colors.muted)]);
        }
    }
    line(frame, area, area.y, title);

    let footer = area.bottom() - 1;
    horizontal(frame, area, area.y + 1, colors.separator);
    horizontal(frame, area, footer - 1, colors.separator);
    let can_select = matches!(navigation.view, View::Network | View::Disk)
        && (devices(navigation.view, metrics).is_some_and(|devices| !devices.devices.is_empty()));
    draw_footer_with(colors, frame, area, footer, context, can_select);

    let body = Rect::new(area.x, area.y + 2, area.width, area.height - 4);
    match navigation.view {
        View::Cpu => cpu(colors, frame, body, metrics, navigation.cpu_offset, display),
        View::Memory => memory(colors, frame, body, metrics),
        View::Gpu if state.gpu && display.gpu => gpu(colors, frame, body, metrics, display),
        View::Gpu => line(
            frame,
            body,
            body.y,
            vec![detail(colors, "GPU display is off")],
        ),
        View::Network | View::Disk => {
            super::devices::device_view(colors, frame, body, navigation, metrics)
        }
        View::Processes => {
            let table = card(colors, frame, body, colors.process_panel);
            render_rows(colors, frame, table, state, metrics, &navigation.processes);
        }
        View::Overview => {}
    }
}

pub(super) fn menu(colors: &Palette, frame: &mut Frame, area: Rect, current: View, cursor: usize) {
    let width = area.width.min(26);
    let height = area.height.saturating_sub(1).min(VIEWS.len() as u16 + 2);
    if height < 3 || width < 10 {
        return;
    }
    let area = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - 1 - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, area);
    let content = card(colors, frame, area, colors.panel);
    line(
        frame,
        content,
        area.y,
        vec![Span::styled("Views", colors.label())],
    );
    horizontal(frame, content, area.y + 1, colors.separator);
    let visible = usize::from(height - 2);
    let start = (cursor + 1).saturating_sub(visible);
    for (index, &(key, label, view)) in VIEWS.iter().enumerate().skip(start).take(visible) {
        let y = area.y + 2 + (index - start) as u16;
        if index == cursor {
            frame.render_widget(
                Block::default().style(colors.base().bg(colors.selection)),
                row(content, y),
            );
        }
        let current = if view == current && index != cursor {
            "• "
        } else {
            "  "
        };
        line(
            frame,
            content,
            y,
            vec![
                accent(current, colors.primary),
                Span::styled(key.to_string(), colors.value()),
                detail(colors, format!("  {label}")),
            ],
        );
    }
}

fn chart_height(height: u16) -> u16 {
    (height / 2).max(4)
}

#[derive(Clone, Copy)]
enum CoreRow<'a> {
    Tier(&'a CpuTier),
    Core(&'static str, usize, Option<u8>),
}

fn core_rows(metrics: Option<&Snapshot>) -> impl Iterator<Item = CoreRow<'_>> + Clone {
    let tiers = cpu_tiers(metrics);
    let generic = metrics
        .filter(|_| tiers.is_empty())
        .map_or(&[][..], |m| m.cores.as_slice());
    tiers
        .iter()
        .flat_map(|tier| {
            let (_, prefix) = core_labels(tier.kind);
            let cores = tier
                .cores
                .iter()
                .enumerate()
                .map(move |(id, &usage)| CoreRow::Core(prefix, id, usage));
            std::iter::once(CoreRow::Tier(tier)).chain(cores)
        })
        .chain(
            generic
                .iter()
                .map(|&(id, usage)| CoreRow::Core("C", id, usage)),
        )
}

pub fn cpu_rows(height: u16, metrics: Option<&Snapshot>) -> usize {
    let rows = core_rows(metrics).count();
    let body = height.saturating_sub(4);
    let visible = body.saturating_sub(chart_height(body) + 2);
    rows.saturating_sub(usize::from(visible))
}

fn cpu(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    metrics: Option<&Snapshot>,
    offset: usize,
    display: Display,
) {
    if area.height <= 5 || !display.cpu_cores {
        cpu_card(colors, frame, area, metrics, display);
        return;
    }
    let height = chart_height(area.height);
    cpu_card(
        colors,
        frame,
        Rect::new(area.x, area.y, area.width, height),
        metrics,
        display,
    );
    let content = card(
        colors,
        frame,
        Rect::new(
            area.x,
            area.y + height + 1,
            area.width,
            area.height - height - 1,
        ),
        colors.compute_panel,
    );
    line(frame, content, content.y, heading(colors, "Cores"));
    let rows = core_rows(metrics);
    let count = rows.clone().count();
    if count == 0 && content.height > 1 {
        line(frame, content, content.y + 1, vec![detail(colors, "N/A")]);
    }
    let visible = usize::from(content.height.saturating_sub(1));
    let offset = offset.min(count.saturating_sub(visible));
    for (index, entry) in rows.skip(offset).take(visible).enumerate() {
        let y = content.y + 1 + index as u16;
        match entry {
            CoreRow::Core(prefix, id, usage) => {
                core_meter(
                    colors,
                    frame,
                    row(content, y),
                    format!("{prefix}{id}"),
                    usage,
                );
            }
            CoreRow::Tier(tier) => {
                let (label, _) = core_labels(tier.kind);
                let title = match tier.frequency_mhz {
                    Some(mhz) => Span::styled(
                        format!("{label}  {:.2} GHz", f64::from(mhz) / 1000.0),
                        colors.label(),
                    ),
                    None => Span::styled(label, colors.label()),
                };
                let usage = tier.active_percent.map(f64::from);
                line(
                    frame,
                    content,
                    y,
                    vec![
                        title,
                        detail(colors, "  "),
                        percent(colors, usage, COMPUTE_LOAD, false),
                    ],
                );
            }
        }
    }
}

fn memory(colors: &Palette, frame: &mut Frame, area: Rect, metrics: Option<&Snapshot>) {
    let area = card(colors, frame, area, colors.panel);
    let values = metrics.and_then(|m| m.ram).map(memory_values);
    let swap = metrics.and_then(|m| m.swap).map(memory_values);
    let pressure = metrics.and_then(Snapshot::memory_pressure);
    let title = if metrics.is_some_and(|m| m.apple.is_some() || m.host_chip.is_some()) {
        "Unified Memory"
    } else {
        "Memory"
    };
    let history = metrics.map_or(&[] as &[u8], |m| &m.memory_history);
    let usage = values.map(|(used, _, _)| f64::from(used));
    let mut title = heading(colors, title);
    title.extend([
        detail(colors, "  "),
        percent(colors, usage, MEMORY_LOAD, false),
    ]);
    line(frame, area, area.y, title);
    let size = |value: f64| format!("{value:.1} GiB");
    let kib = |value: Option<u64>| value.map(|value| size(value as f64 / 1_048_576.0));
    let details = metrics.map(|m| &m.memory_details);
    let available = values.map(|(_, used, total)| (total - used).max(0.0));
    let rows = [
        ("Used", values.map(|(_, used, _)| size(used))),
        ("Available", available.map(size)),
        ("Total", values.map(|(_, _, total)| size(total))),
        ("Wired", kib(details.and_then(|m| m.wired_kib))),
        ("Compressed", kib(details.and_then(|m| m.compressed_kib))),
        ("Cached files", kib(details.and_then(|m| m.cached_kib))),
        (
            "Swap",
            swap.map(|(_, used, total)| format!("{used:.1} / {total:.1} GiB")),
        ),
        (
            "Pressure",
            pressure.map(|pressure| {
                match pressure {
                    MemoryPressure::Normal => "Normal",
                    MemoryPressure::Warning => "Warning",
                    MemoryPressure::Critical => "Critical",
                }
                .into()
            }),
        ),
    ];
    let count = rows.len().min(usize::from(area.height.saturating_sub(3)));
    for (y, (label, value)) in rows.into_iter().take(count).enumerate() {
        let style = match (label, pressure) {
            ("Pressure", Some(MemoryPressure::Warning)) => colors.warning,
            ("Pressure", Some(MemoryPressure::Critical)) => MEMORY_LOAD.color(colors, 100.0),
            ("Pressure", Some(MemoryPressure::Normal)) => colors.primary,
            _ => colors.foreground,
        };
        line(
            frame,
            area,
            area.y + 1 + y as u16,
            vec![
                detail(colors, format!("{label:<13}")),
                accent(value.unwrap_or_else(|| "N/A".into()), style),
            ],
        );
    }
    let y = area.y + count as u16 + 2;
    chart(
        colors,
        frame,
        Rect::new(area.x, y, area.width, area.bottom() - y),
        history,
        MEMORY_LOAD,
    );
}

fn gpu(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    metrics: Option<&Snapshot>,
    display: Display,
) {
    let apple = metrics.and_then(|m| m.apple.as_ref());
    let gpu = apple.map(|hardware| &hardware.gpu);
    let content = card(colors, frame, area, colors.panel);
    gpu_summary(
        colors,
        frame,
        content,
        gpu,
        apple.and_then(|hardware| hardware.chip_name.as_deref()),
        display,
    );
}

fn gpu_summary(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    gpu: Option<&Gpu>,
    chip: Option<&str>,
    display: Display,
) {
    let count = gpu.and_then(|gpu| gpu.core_count);
    let usage = gpu.and_then(|gpu| gpu.active_percent);
    let sensors = gpu.map_or(Sensors::default(), |gpu| gpu.sensors);
    let history = gpu.map_or(&[] as &[u8], |gpu| &gpu.history);
    let mut title = heading(colors, "GPU");
    title.extend([
        detail(colors, "  "),
        percent(colors, usage.map(f64::from), COMPUTE_LOAD, false),
    ]);
    line(frame, area, area.y, title);

    if usage.is_none() && chip.is_none() {
        line(
            frame,
            area,
            area.y + 1,
            vec![accent("GPU counters unavailable", colors.muted)],
        );
    }
    if let Some(chip) = chip {
        line(
            frame,
            area,
            area.y + 1,
            vec![detail(
                colors,
                match count {
                    Some(count) => format!("{chip} · {count} cores"),
                    None => chip.to_owned(),
                },
            )],
        );
    }
    let readings = sensor_readings(colors, sensors, usize::from(area.width), display);
    if area.height >= 4 && !readings.is_empty() {
        line(frame, area, area.bottom() - 1, readings);
    }
    chart(
        colors,
        frame,
        Rect::new(
            area.x,
            area.y + 2,
            area.width,
            area.height.saturating_sub(3),
        ),
        history,
        COMPUTE_LOAD,
    );
}

fn chart(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    samples: &[u8],
    thresholds: LoadThresholds,
) {
    if samples.is_empty() && area.height > 0 {
        line(frame, area, area.y, vec![detail(colors, "History: N/A")]);
        return;
    }
    load_history_with(colors, frame, area, samples, thresholds);
}
