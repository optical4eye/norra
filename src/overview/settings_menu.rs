use super::*;
use crate::settings::{Menu, Setting};

pub(super) fn render(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    menu: &Menu,
    display: Display,
    gpu_allowed: bool,
) {
    let width = area.width.min(42);
    let available = area.height.saturating_sub(1);
    if width < 16 || available < 3 {
        return;
    }

    let rows = Setting::ALL;
    let height = available.min(if menu.confirm_reset {
        3
    } else {
        rows.len() as u16 + 3
    });
    let popup = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (available - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, popup);
    let body = card(colors, frame, popup, colors.panel);
    if menu.confirm_reset {
        line(frame, body, body.y, heading(colors, "Reset to defaults?"));
        line(
            frame,
            body,
            body.y + 1,
            vec![detail(colors, "Reset display and process preferences.")],
        );
        return;
    }
    line(frame, body, body.y, heading(colors, "Settings"));
    horizontal(frame, body, body.y + 1, colors.separator);
    let show_notice = height as usize >= rows.len() + 3;
    let visible = usize::from(height - 2 - u16::from(show_notice));
    let start = (menu.cursor + 1).saturating_sub(visible);
    for (index, setting) in rows.into_iter().enumerate().skip(start).take(visible) {
        let y = body.y + 2 + (index - start) as u16;
        if index == menu.cursor {
            frame.render_widget(
                Block::default().style(colors.base().bg(colors.selection)),
                row(body, y),
            );
        }
        let value = if setting == Setting::Gpu && !gpu_allowed {
            "Off (CLI)"
        } else {
            setting.value(display)
        };
        let label = setting.label();
        let value_width = value.chars().count();
        let label_width =
            usize::from(body.width).saturating_sub(value_width + usize::from(!value.is_empty()));
        let label: String = label.chars().take(label_width).collect();
        let spaces = usize::from(body.width).saturating_sub(label.len() + value_width);
        line(
            frame,
            body,
            y,
            vec![
                detail(colors, label),
                Span::raw(" ".repeat(spaces)),
                Span::styled(value, colors.value()),
            ],
        );
    }
    if show_notice {
        line(
            frame,
            body,
            body.bottom() - 1,
            vec![accent("Changes are saved automatically.", colors.muted)],
        );
    }
}
