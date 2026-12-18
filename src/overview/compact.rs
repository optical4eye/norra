use super::*;

fn load(colors: &Palette, metrics: Option<&Snapshot>, view: View) -> Span<'static> {
    let value = metrics.and_then(|m| match view {
        View::Cpu => m.cpu_percent,
        View::Memory => m.ram.map(Memory::percent),
        View::Gpu => m.apple.as_ref()?.gpu.active_percent,
        _ => None,
    });
    let thresholds = if view == View::Memory {
        MEMORY_LOAD
    } else {
        COMPUTE_LOAD
    };
    percent(colors, value.map(f64::from), thresholds, false)
}

fn rates(colors: &Palette, device: Option<&Throughput>, disk: bool) -> Vec<Span<'static>> {
    let (a, b) = if disk { ("R", "W") } else { ("↓", "↑") };
    let rate = |index| {
        device
            .and_then(|d| d.bytes_per_second)
            .map_or_else(|| "N/A".into(), |pair| format_rate(pair[index], false))
    };
    vec![
        accent(format!("{a}{}", rate(0)), colors.traffic_values[0]),
        accent(format!(" {b}{}", rate(1)), colors.traffic_values[1]),
    ]
}

pub(super) fn overview(
    colors: &Palette,
    frame: &mut Frame,
    state: &Overview,
    metrics: Option<&Snapshot>,
    context: Context,
    nav: &Navigation,
) {
    let area = frame.area();
    line(
        frame,
        area,
        area.y,
        vec![Span::styled("norra", colors.label())],
    );
    fan_readings(colors, frame, area, metrics, 7);
    let footer = area.bottom() - 1;
    let mut top = area.y + 1;
    // Keep room for the table header, selected process and any search input.
    let searching = nav.processes.previous_query.is_some() || !nav.processes.query.is_empty();
    let limit = footer.saturating_sub(2 + u16::from(searching));
    if top < limit {
        let mut summary = vec![
            detail(colors, "CPU "),
            load(colors, metrics, View::Cpu),
            detail(colors, if area.width >= 18 { "  Mem " } else { " M " }),
            load(colors, metrics, View::Memory),
        ];
        if area.width >= 28 && state.gpu && nav.display.gpu {
            summary.extend([detail(colors, "  GPU "), load(colors, metrics, View::Gpu)]);
        }
        line(frame, area, top, summary);
        top += 1;
    }
    if top < limit
        && area.width >= 38
        && let Some(m) = metrics
    {
        let mut traffic = vec![detail(colors, "Net ")];
        traffic.extend(rates(colors, m.network.active(), false));
        traffic.push(detail(colors, "  Disk "));
        traffic.extend(rates(colors, m.disk.active(), true));
        line(frame, area, top, traffic);
        top += 1;
    }
    render_rows(
        colors,
        frame,
        Rect::new(area.x, top, area.width, footer - top),
        state,
        metrics,
        &nav.processes,
    );
    draw_footer(colors, frame, area, footer, context);
}

pub(super) fn specialized(
    colors: &Palette,
    frame: &mut Frame,
    state: &Overview,
    metrics: Option<&Snapshot>,
    context: Context,
    nav: &Navigation,
) {
    let area = frame.area();
    if area.width < 16 || area.height < 4 {
        frame.render_widget(Paragraph::new("Resize or Esc"), area);
        return;
    }
    let view = nav.view;
    line(frame, area, area.y, heading(colors, view.label()));
    let body = Rect::new(area.x, area.y + 1, area.width, area.height - 2);
    match view {
        View::Processes => render_rows(colors, frame, body, state, metrics, &nav.processes),
        View::Network | View::Disk => {
            let disk = view == View::Disk;
            let name = if disk { &nav.disk } else { &nav.network };
            let devices = views::devices(view, metrics);
            let selected =
                devices.and_then(|d| d.devices.iter().find(|t| Some(&t.device) == name.as_ref()));
            line(
                frame,
                body,
                body.y,
                vec![detail(
                    colors,
                    selected.map_or("All", |d| &d.device).to_owned(),
                )],
            );
            let current = selected.or_else(|| devices?.all.as_ref());
            line(frame, body, body.y + 1, rates(colors, current, disk));
            if let Some(device) = current
                && body.height >= 4
            {
                let [primary, secondary] = &device.history;
                let height = (body.height - 2) / 2 * 2;
                frame.render_widget(
                    HistoryChart::Throughput {
                        colors,
                        primary,
                        secondary,
                    },
                    Rect::new(body.x, body.y + 2, body.width, height),
                );
            }
        }
        View::Gpu if !state.gpu || !nav.display.gpu => {
            line(frame, body, body.y, vec![detail(colors, "GPU off")])
        }
        _ => {
            line(frame, body, body.y, vec![load(colors, metrics, view)]);
            if let Some(m) = metrics {
                let (samples, thresholds) = match view {
                    View::Memory => (m.memory_history.as_slice(), MEMORY_LOAD),
                    View::Gpu => (
                        m.apple
                            .as_ref()
                            .map_or(&[][..], |hw| hw.gpu.history.as_slice()),
                        COMPUTE_LOAD,
                    ),
                    _ => (m.cpu_history.as_slice(), COMPUTE_LOAD),
                };
                load_history_with(
                    colors,
                    frame,
                    Rect::new(body.x, body.y + 1, body.width, body.height - 1),
                    samples,
                    thresholds,
                );
            }
        }
    }
    draw_footer(colors, frame, area, area.bottom() - 1, context);
}
