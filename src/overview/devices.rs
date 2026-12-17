use super::views::devices;
use super::*;
use crate::metrics::DiskVolume;
pub(super) fn device_view(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    navigation: &Navigation,
    metrics: Option<&Snapshot>,
) {
    let disk = navigation.view == View::Disk;
    let devices = devices(navigation.view, metrics);
    let choices = device_choices(navigation.view, metrics);
    let preferred = if disk {
        &navigation.disk
    } else {
        &navigation.network
    };
    let selected = choices
        .iter()
        .position(|choice| *choice == preferred.as_deref())
        .unwrap_or_default();
    let wide = area.width >= 48;
    let list_width = if wide {
        (area.width / 4).clamp(15, 27)
    } else {
        area.width
    };
    let list_height = if wide {
        area.height
    } else {
        (area.height / 3).clamp(2, 5)
    };
    let list = card(
        colors,
        frame,
        Rect::new(area.x, area.y, list_width, list_height),
        colors.panel,
    );
    line(
        frame,
        list,
        list.y,
        heading(colors, if disk { "Devices" } else { "Interfaces" }),
    );
    let visible = usize::from(list.height - 1);
    let start = (selected + 1).saturating_sub(visible);
    let (x, y, width, height) = if wide {
        (
            area.x + list_width + 1,
            area.y,
            area.width - list_width - 1,
            area.height,
        )
    } else {
        (
            area.x,
            area.y + list_height + 1,
            area.width,
            area.height - list_height - 1,
        )
    };
    for (index, choice) in choices.iter().enumerate().skip(start).take(visible) {
        let y = list.y + 1 + (index - start) as u16;
        if index == selected {
            frame.render_widget(
                Block::default().style(colors.base().bg(colors.selection)),
                row(list, y),
            );
        }
        line(
            frame,
            list,
            y,
            vec![detail(colors, choice.unwrap_or("All").to_owned())],
        );
    }
    let content = card(colors, frame, Rect::new(x, y, width, height), colors.panel);
    let chosen = choices[selected];
    let throughput = devices.and_then(|devices| {
        chosen.map_or(devices.all.as_ref(), |name| {
            devices.devices.iter().find(|device| device.device == name)
        })
    });
    device_details(colors, frame, content, disk, chosen, throughput, metrics);
}

fn device_details(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    disk: bool,
    name: Option<&str>,
    throughput: Option<&Throughput>,
    metrics: Option<&Snapshot>,
) {
    let mut title = heading(colors, if disk { "Disk" } else { "Network" });
    title.push(detail(colors, format!("  {}", name.unwrap_or("All"))));
    line(frame, area, area.y, title);
    let (rx, tx) = if disk {
        ("Read", "Write")
    } else {
        ("RX", "TX")
    };
    let rates = throughput.and_then(|device| device.bytes_per_second);
    if area.height >= 2 {
        let reading =
            |index| rates.map_or_else(|| "N/A".into(), |rates| format_rate(rates[index], true));
        line(
            frame,
            area,
            area.y + 1,
            vec![
                accent(format!("{rx} {}", reading(0)), colors.traffic_values[0]),
                detail(colors, "    "),
                accent(format!("{tx} {}", reading(1)), colors.traffic_values[1]),
            ],
        );
    }
    if area.height >= 3
        && let Some(data) = throughput
    {
        line(
            frame,
            area,
            area.y + 2,
            vec![detail(
                colors,
                format!(
                    "Total  {rx} {}  {tx} {}",
                    format_size(data.total_bytes[0] / 1024),
                    format_size(data.total_bytes[1] / 1024)
                ),
            )],
        );
    }
    let mut end = area.bottom();
    let mut top = area.y.saturating_add(3);
    if disk {
        if top + 2 < end
            && let Some([read, write]) = throughput.and_then(|data| data.iops)
        {
            line(
                frame,
                area,
                top,
                vec![detail(
                    colors,
                    format!("IOPS  Read {read:.1}  Write {write:.1}"),
                )],
            );
            top += 1;
        }
        let volumes = metrics.map_or(&[][..], |m| m.disk_volumes.as_slice());
        let shown = volumes
            .len()
            .min(usize::from(end.saturating_sub(top).saturating_sub(4)))
            .min(usize::from(area.height / 2));
        if shown > 0 {
            end -= 2 + shown as u16;
            apfs_volumes(colors, frame, area, end, &volumes[..shown]);
        }
    } else if let Some(info) = metrics.and_then(|m| m.interface_info.get(name?))
        && top + 2 < end
    {
        let status = if info.up { "Up" } else { "Down" };
        let speed = info.speed_bps.map_or_else(
            || "N/A".to_owned(),
            |bits| format!("{:.0} Mb/s", bits as f64 / 1_000_000.0),
        );
        line(
            frame,
            area,
            top,
            vec![detail(colors, format!("Link {status}   Speed {speed}"))],
        );
        top += 1;
        for ip in info
            .addresses
            .iter()
            .take(usize::from(end.saturating_sub(top + 2)))
        {
            line(frame, area, top, vec![detail(colors, ip.to_string())]);
            top += 1;
        }
    }
    let (primary, secondary) = throughput.map_or((&[][..], &[][..]), |device| {
        (device.history[0].as_slice(), device.history[1].as_slice())
    });
    let height = end.saturating_sub(top) / 2 * 2;
    if height > 0 {
        if primary.is_empty() && secondary.is_empty() {
            line(frame, area, top, vec![detail(colors, "History: N/A")]);
        } else {
            frame.render_widget(
                HistoryChart::Throughput {
                    colors,
                    primary,
                    secondary,
                },
                Rect::new(area.x, top, area.width, height),
            );
        }
    }
}

fn apfs_volumes(colors: &Palette, frame: &mut Frame, area: Rect, y: u16, volumes: &[DiskVolume]) {
    let rows = volumes
        .iter()
        .map(|volume| {
            [
                format_size(volume.used_kib),
                format_size(volume.free_kib),
                format_size(volume.total_kib),
            ]
        })
        .collect::<Vec<_>>();
    let mut headers = ["Used", "Free", "Capacity"];
    let column_widths = |headers: [&str; 3]| -> [usize; 3] {
        std::array::from_fn(|index| {
            rows.iter()
                .map(|row| row[index].len())
                .fold(headers[index].len(), usize::max)
        })
    };
    let mut widths = column_widths(headers);
    let available = usize::from(area.width);
    let mut gap = 2;
    if widths.iter().sum::<usize>() + 3 * gap + "Mount".len() > available {
        headers[2] = "Total";
        widths = column_widths(headers);
        gap = 1;
    }
    let path_width = available.saturating_sub(widths.iter().sum::<usize>() + 3 * gap);
    line(
        frame,
        area,
        y,
        vec![Span::styled("APFS volumes", colors.label())],
    );
    if path_width < "Mount".len() {
        return;
    }
    let path_width = volumes
        .iter()
        .map(|volume| Span::raw(volume.mount.as_str()).width())
        .fold("Mount".len(), usize::max)
        .min(path_width);
    let header = Row::new(
        [Cell::from("Mount").style(colors.label())]
            .into_iter()
            .chain(headers.into_iter().zip(widths).map(|(label, width)| {
                Cell::from(format!("{label:>width$}")).style(colors.label())
            })),
    );
    let cells = volumes.iter().zip(rows).map(|(volume, values)| {
        Row::new(
            [Cell::from(mount_label(&volume.mount, path_width))]
                .into_iter()
                .chain(
                    values
                        .into_iter()
                        .zip(widths)
                        .map(|(value, width)| Cell::from(format!("{value:>width$}"))),
                ),
        )
    });
    let columns = [path_width]
        .into_iter()
        .chain(widths)
        .map(|width| Constraint::Length(width as u16));
    frame.render_widget(
        Table::new(cells, columns)
            .header(header)
            .column_spacing(gap as u16),
        Rect::new(area.x, y + 1, area.width, 1 + volumes.len() as u16),
    );
}

fn mount_label(path: &str, width: usize) -> String {
    if Span::raw(path).width() <= width {
        return path.to_owned();
    }
    let mut used = 1;
    let mut start = path.len();
    for (index, ch) in path.char_indices().rev() {
        let mut bytes = [0; 4];
        let current = Span::raw(&*ch.encode_utf8(&mut bytes)).width();
        if used + current > width {
            break;
        }
        used += current;
        start = index;
    }
    format!("…{}", &path[start..])
}
