use super::*;

pub(super) fn draw_footer(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    y: u16,
    context: Context,
) {
    draw_footer_with(colors, frame, area, y, context, false);
}

pub(super) fn draw_footer_with(
    colors: &Palette,
    frame: &mut Frame,
    area: Rect,
    y: u16,
    context: Context,
    can_select: bool,
) {
    let screen = frame.area();
    let mut hints: Vec<_> = interaction::footer(context)
        .filter(|s| {
            !matches!(
                s.action,
                interaction::Action::Details | interaction::Action::Tree
            ) || area.width >= 88
        })
        .filter(|shortcut| {
            context != Context::Signal
                || shortcut.action != interaction::Action::Confirm
                || context.fits(screen.width, screen.height)
        })
        .map(|s| shortcut_spans(colors, s))
        .collect();
    let navigation = match context {
        Context::Views | Context::Settings => Some("Navigate"),
        Context::Screen(View::Network | View::Disk) if can_select => Some("Select"),
        _ => None,
    };
    if let Some(label) = navigation {
        hints.insert(
            usize::from(matches!(context, Context::Screen(_))),
            [
                Span::styled(interaction::vertical_keys(), colors.value()),
                accent(format!(" {label}"), colors.foreground),
            ],
        );
    }
    if context == Context::Settings {
        hints.insert(
            1,
            [
                Span::styled(interaction::settings_change_keys(), colors.value()),
                accent(" Change", colors.foreground),
            ],
        );
    }
    while hints.len() > 1
        && hints.iter().flatten().map(Span::width).sum::<usize>() + hints.len() - 1
            > usize::from(area.width)
    {
        hints.remove(hints.len() - 2);
    }
    let text_width: usize = hints.iter().flatten().map(Span::width).sum();
    let free = usize::from(area.width).saturating_sub(text_width);
    let gaps = hints.len().saturating_sub(1).max(1);
    let offset = |index| index * free / gaps;
    let mut spans = Vec::new();
    for (index, hint) in hints.into_iter().enumerate() {
        if index > 0 {
            spans.push(Span::raw(" ".repeat(offset(index) - offset(index - 1))));
        }
        spans.extend(hint);
    }
    line(frame, area, y, spans);
}

fn shortcut_spans(colors: &Palette, shortcut: &Shortcut) -> [Span<'static>; 2] {
    [
        Span::styled(shortcut.key, colors.value()),
        accent(format!(" {}", shortcut.label), colors.foreground),
    ]
}

fn help_lines(colors: &Palette) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for group in GROUPS {
        let entries = group.entries.iter();
        lines.push(Line::from(accent(group.label, colors.muted)));
        lines.extend(
            entries.map(|shortcut| Line::from(Vec::from(shortcut_spans(colors, shortcut)))),
        );
        if group.label == "Views" {
            lines.extend(VIEWS.iter().map(|(key, label, _)| {
                Line::from(vec![
                    Span::styled(key.to_string(), colors.value()),
                    detail(colors, format!(" {label}")),
                ])
            }));
        }
    }
    lines
}

pub fn help_scroll_limit(height: u16) -> usize {
    let lines = GROUPS
        .iter()
        .map(|group| 1 + group.entries.len())
        .sum::<usize>()
        + VIEWS.len();
    lines.saturating_sub(usize::from(height.saturating_sub(2)))
}

pub(super) fn help(colors: &Palette, frame: &mut Frame, area: Rect, offset: usize) {
    let lines = help_lines(colors);
    let width = area.width.min(34);
    let height = (lines.len() as u16 + 1).min(area.height.saturating_sub(1));
    let popup = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - 1 - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, popup);
    let inset = u16::from(width >= 24);
    frame.render_widget(
        Block::default().style(colors.base().bg(colors.panel)),
        popup,
    );
    let inner = Rect::new(popup.x + inset, popup.y, width - 2 * inset, height);
    let limit = lines.len().saturating_sub(usize::from(height - 1));
    let lines = std::iter::once(Line::from(Span::styled("Help", colors.label())))
        .chain(lines.into_iter().skip(offset.min(limit)))
        .take(usize::from(height))
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(lines), inner);
}
