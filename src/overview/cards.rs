use super::*;

pub(super) fn cpu_card(
    colors: &Palette,
    frame: &mut Frame,
    outer: Rect,
    metrics: Option<&Snapshot>,
    display: Display,
) {
    let area = card(colors, frame, outer, colors.compute_panel);
    let mut title = heading(colors, "CPU");
    title.push(Span::raw("    "));
    let usage = metrics.and_then(|m| m.cpu_percent).map(f64::from);
    title.push(percent(colors, usage, COMPUTE_LOAD, true));
    line(frame, area, area.y, title);

    let samples = metrics.map_or(&[] as &[u8], |m| m.cpu_history.as_slice());
    let summary = area.bottom() - 2;
    let chart = Rect::new(area.x, area.y + 1, area.width, summary - area.y - 1);
    load_history(colors, frame, chart, samples);

    let average = metrics.and_then(|m| m.load_average);
    let average =
        average.map(|[one, five, fifteen]| format!("Load {one:.2}  {five:.2}  {fifteen:.2}"));
    let sensors = metrics
        .and_then(|m| m.apple.as_ref())
        .map(|hardware| hardware.cpu);
    let divider = if area.width >= 54 {
        "   │   "
    } else {
        " │ "
    };
    let reserve = average
        .as_ref()
        .map_or(0, |load| load.len() + divider.chars().count());
    let mut readings = sensors.map_or_else(Vec::new, |sensors| {
        sensor_readings(
            colors,
            sensors,
            usize::from(area.width).saturating_sub(reserve),
            display,
        )
    });
    if let Some(load) = average.filter(|load| load.len() <= usize::from(area.width)) {
        if !readings.is_empty() {
            readings.push(accent(divider, colors.muted));
        }
        readings.push(detail(colors, load));
    }
    line(frame, area, summary, readings);
}

pub(super) fn cores_card(
    colors: &Palette,
    frame: &mut Frame,
    outer: Rect,
    metrics: Option<&Snapshot>,
) {
    let area = card(colors, frame, outer, colors.compute_panel);

    if let Some(hardware) = metrics.and_then(|m| m.apple.as_ref())
        && !hardware.cpu_tiers.is_empty()
    {
        let tiers = &hardware.cpu_tiers[..hardware
            .cpu_tiers
            .len()
            .min(usize::from(area.height.div_ceil(2)))];
        let mut next = area.y;
        let mut core_count: usize = tiers.iter().map(|tier| tier.cores.len().max(1)).sum();
        let mut budget = (usize::from(area.height) + 1 - tiers.len()).min(core_count);
        for (index, tier) in tiers.iter().enumerate() {
            let count = tier.cores.len().max(1);
            let remaining_tiers = tiers.len() - index - 1;
            let height = (budget * count / core_count).clamp(1, budget - remaining_tiers);
            core_tier(
                colors,
                frame,
                Rect::new(area.x, next, area.width, height as u16),
                tier.kind,
                tier.active_percent,
                tier.cores.iter().copied(),
            );
            next += height as u16 + 1;
            budget -= height;
            core_count -= count;
        }
        return;
    }

    let mut title = heading(colors, "Cores");
    let cores = metrics.map_or(&[] as &[(usize, Option<u8>)], |m| m.cores.as_slice());
    title.push(detail(
        colors,
        if cores.is_empty() {
            "  N/A".to_string()
        } else {
            format!("  ({})", cores.len())
        },
    ));
    let columns = if area.width >= 42 && cores.len() > usize::from(area.height - 1) {
        2
    } else {
        1
    };
    if cores.len() > usize::from((area.height - 1) * columns) {
        title.push(accent("  2 All cores", colors.muted));
    }
    line(frame, area, area.y, title);
    let width = area.width / columns;
    let rows = area.height - 1;
    for (index, &(id, value)) in cores.iter().take(usize::from(rows * columns)).enumerate() {
        let index = index as u16;
        core_meter(
            colors,
            frame,
            Rect::new(
                area.x + index / rows * width,
                area.y + 1 + index % rows,
                width - 1,
                1,
            ),
            format!("C{id}"),
            value,
        );
    }
}

fn core_tier(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    kind: CoreKind,
    usage: Option<u8>,
    cores: impl ExactSizeIterator<Item = Option<u8>>,
) {
    let (label, prefix) = match kind {
        CoreKind::Super => ("S-cores", "S"),
        CoreKind::Performance => ("P-cores", "P"),
        CoreKind::Efficiency => ("E-cores", "E"),
    };
    let mut title = heading(colors, label);
    let count = format!(" ({})", cores.len());
    let usage = percent(colors, usage.map(f64::from), COMPUTE_LOAD, false);
    let heading_width = if area.width >= 42 { 22 } else { 20 };
    let spacing = if title.iter().map(Span::width).sum::<usize>() + count.len() + 3 + usage.width()
        <= heading_width
    {
        "   "
    } else {
        " "
    };
    title.extend([detail(colors, count), detail(colors, spacing), usage]);
    line(frame, area, area.y, title);
    if cores.len() > usize::from(area.height) || area.width < 28 {
        if area.height > 1 {
            line(
                frame,
                area,
                area.y + 1,
                vec![accent("2 View all cores", colors.muted)],
            );
        }
        return;
    }
    {
        let heading_width = heading_width as u16;
        let details = Rect::new(
            area.x + heading_width,
            area.y,
            area.width - heading_width,
            area.height,
        );
        for (index, usage) in cores.take(usize::from(area.height)).enumerate() {
            core_meter(
                colors,
                frame,
                row(details, area.y + index as u16),
                format!("{prefix}{index}"),
                usage,
            );
        }
    }
}

pub(super) fn core_meter(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    label: String,
    usage: Option<u8>,
) {
    line(frame, area, area.y, vec![accent(label, colors.muted)]);
    right(
        frame,
        area,
        area.y,
        vec![percent(colors, usage.map(f64::from), COMPUTE_LOAD, false)],
    );
    if let Some(value) = usage
        && area.width >= 13
    {
        frame.render_widget(
            LoadMeter {
                colors,
                value,
                thresholds: COMPUTE_LOAD,
                symbol: "◼",
            },
            Rect::new(area.x + 5, area.y, area.width - 11, 1),
        );
    }
}

fn load_history(colors: &Palette, frame: &mut Frame, area: Rect, samples: &[u8]) {
    load_history_with(colors, frame, area, samples, COMPUTE_LOAD);
}

pub(super) fn load_history_with(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    samples: &[u8],
    thresholds: LoadThresholds,
) {
    let width = if samples.len() >= crate::metrics::HISTORY_LENGTH {
        area.width
    } else {
        area.width.min(samples.len().div_ceil(2) as u16)
    };
    let chart = Rect::new(area.right() - width, area.y, width, area.height);
    frame.render_widget(
        HistoryChart::Load {
            colors,
            samples,
            thresholds,
        },
        chart,
    );
}

pub(super) fn gpu_card(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    gpu: Option<&Gpu>,
    display: Display,
) {
    let mut title = heading(colors, "GPU");
    if gpu.is_none() && area.width >= 14 {
        line(frame, area, area.y, title);
        line(
            frame,
            area,
            area.y + 1,
            vec![accent("No telemetry", colors.muted)],
        );
        return;
    }
    title.push(detail(colors, "  "));
    let usage = gpu.and_then(|gpu| gpu.active_percent);
    title.push(percent(colors, usage.map(f64::from), COMPUTE_LOAD, false));
    let cores = gpu.and_then(|gpu| gpu.core_count);
    if let Some(cores) = cores {
        let label = format!("  {cores} cores");
        if title.iter().map(Span::width).sum::<usize>() + label.len() <= usize::from(area.width) {
            title.push(detail(colors, label));
        }
    }
    line(frame, area, area.y, title);
    let summary = area.bottom() - 2;
    let height = (summary - area.y - 1).min(3);
    let chart = Rect::new(area.x, summary - height, area.width, height);
    let samples = gpu.map_or(&[] as &[u8], |gpu| gpu.history.as_slice());
    load_history(colors, frame, chart, samples);
    let sensors = gpu.map(|gpu| gpu.sensors);
    if let Some(sensors) = sensors {
        line(
            frame,
            area,
            summary,
            sensor_readings(colors, sensors, usize::from(area.width), display),
        );
    }
}

pub(super) fn sensor_readings(
    colors: &Palette,
    sensors: Sensors,
    width: usize,
    display: Display,
) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut remaining = width;
    for value in [
        display.temperature(sensors.temperature_c),
        sensors
            .frequency_mhz
            .map(|value| format!("{:.2} GHz", f64::from(value) / 1000.0)),
        sensors.power_w.map(|value| format!("{value:.1} W")),
    ]
    .into_iter()
    .flatten()
    {
        let separator = if spans.is_empty() { "" } else { "  " };
        let length = separator.len() + value.chars().count();
        if length <= remaining {
            spans.push(detail(colors, format!("{separator}{value}")));
            remaining -= length;
        }
    }
    spans
}

pub(super) fn memory_values(memory: Memory) -> (u8, f64, f64) {
    const GIB_KIB: f64 = 1_048_576.0;
    (
        memory.percent(),
        memory.used_kib as f64 / GIB_KIB,
        memory.total_kib as f64 / GIB_KIB,
    )
}

pub(super) fn memory_card(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    swap: bool,
    memory: Option<(u8, f64, f64)>,
    pressure: Option<MemoryPressure>,
) {
    let mut title = heading(
        colors,
        if swap {
            "Swap"
        } else if area.width >= 14 {
            "Memory"
        } else {
            "Mem"
        },
    );
    let width = usize::from(area.width);
    let thresholds = if swap {
        INFORMATIONAL_LOAD
    } else {
        MEMORY_LOAD
    };
    if swap && memory.is_some_and(|(_, _, total)| total == 0.0) {
        line(frame, area, area.y, title);
        line(
            frame,
            area,
            area.y + 1,
            vec![accent("Inactive", colors.muted)],
        );
        return;
    }
    let memory = memory.filter(|&(_, _, total)| total > 0.0);
    let usage = percent(
        colors,
        memory.map(|(used, _, _)| f64::from(used)),
        thresholds,
        false,
    );
    let spacing = if area.width >= 17 { "  " } else { " " };
    let split =
        title.iter().map(Span::width).sum::<usize>() + spacing.len() + usage.width() > width;
    if split {
        line(frame, area, area.y + 1, vec![usage]);
    } else {
        title.extend([detail(colors, spacing), usage]);
    }

    if let Some((usage, used, total)) = memory {
        let capacity = format!(" ({total:.0} GiB)");
        if !swap && !split && title.iter().map(Span::width).sum::<usize>() + capacity.len() <= width
        {
            title.push(detail(colors, capacity));
        }
        let meter_y = area.y + 2;
        frame.render_widget(
            LoadMeter {
                colors,
                value: usage,
                thresholds,
                symbol: "▇",
            },
            row(area, meter_y),
        );
        let unit = "GiB";
        if let Some(amount) = [
            format!("{used:.1} / {total:.1} {unit}"),
            format!("{used:.1}/{total:.1} {unit}"),
            format!("{used:.1}/{total:.1}"),
            format!("{used:.0}/{total:.0}"),
        ]
        .into_iter()
        .find(|amount| amount.len() <= width)
        {
            line(frame, area, meter_y + 1, vec![detail(colors, amount)]);
        }
        if !swap && meter_y + 2 < area.bottom() && area.width >= 16 {
            let pressure = match pressure {
                Some(MemoryPressure::Normal) => Span::styled("Normal", colors.value()),
                Some(MemoryPressure::Warning) => accent("Warning", colors.warning),
                Some(MemoryPressure::Critical) => {
                    accent("Critical", MEMORY_LOAD.color(colors, 100.0))
                }
                None => detail(colors, "N/A"),
            };
            let label = if pressure.width() + 10 <= width {
                "Pressure: "
            } else {
                "Press. "
            };
            line(
                frame,
                area,
                meter_y + 2,
                vec![detail(colors, label), pressure],
            );
        }
    }
    line(frame, area, area.y, title);
}

pub(super) struct Traffic<'a> {
    device: &'a str,
    rates: Option<[u64; 2]>,
    primary: &'a [u8],
    secondary: &'a [u8],
}

impl<'a> From<&'a Throughput> for Traffic<'a> {
    fn from(value: &'a Throughput) -> Self {
        Self {
            device: &value.device,
            rates: value.bytes_per_second,
            primary: &value.history[0],
            secondary: &value.history[1],
        }
    }
}

pub(super) fn throughput_card(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    disk: bool,
    traffic: Option<Traffic<'_>>,
) {
    let label = if disk {
        "Disk"
    } else if area.width >= 16 {
        "Network"
    } else {
        "Net"
    };
    let mut header = heading(colors, label);
    if let Some(traffic) = &traffic
        && area.width as usize >= label.len() + traffic.device.chars().count() + 6
    {
        header.push(accent(format!("  {}", traffic.device), colors.muted));
    }
    line(frame, area, area.y, header);
    let Some(traffic) = traffic else {
        right(frame, area, area.y + 1, vec![detail(colors, "N/A")]);
        return;
    };
    let Some([read, write]) = traffic.rates else {
        right(frame, area, area.y + 1, vec![detail(colors, "N/A")]);
        return;
    };
    let (read_label, write_label) = if disk { ("R", "W") } else { ("↓", "↑") };
    let content_width = usize::from(area.width);
    let standard = (
        format!("{read_label} {}", format_rate(read, true)),
        format!("{write_label} {}", format_rate(write, true)),
    );
    let (read, write) = if area.width >= 23
        && standard.0.chars().count() + standard.1.chars().count() + 2 <= content_width
    {
        standard
    } else {
        (
            format!("{read_label}{}", format_rate(read, false)),
            format!("{write_label}{}", format_rate(write, false)),
        )
    };
    let gap = if read.chars().count() + write.chars().count() + 2 <= content_width {
        "  "
    } else {
        " "
    };
    line(
        frame,
        area,
        area.y + 1,
        vec![
            accent(read, colors.traffic_values[0]),
            detail(colors, gap),
            accent(write, colors.traffic_values[1]),
        ],
    );
    let width = area.width.min(traffic.primary.len().div_ceil(2) as u16);
    let graph_height = (area.height - 2).min(4);
    frame.render_widget(
        HistoryChart::Throughput {
            colors,
            primary: traffic.primary,
            secondary: traffic.secondary,
        },
        Rect::new(area.right() - width, area.y + 2, width, graph_height),
    );
}
