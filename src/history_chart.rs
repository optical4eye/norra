use ratatui::{buffer::Buffer, layout::Rect, style::Color, widgets::Widget};

use crate::theme::{LoadThresholds, Palette};

/// Oldest-to-newest samples, normalized to 0–100 by the caller.
pub enum HistoryChart<'a> {
    Load {
        colors: &'a Palette,
        samples: &'a [u8],
        thresholds: LoadThresholds,
    },
    Throughput {
        colors: &'a Palette,
        primary: &'a [u8],
        secondary: &'a [u8],
    },
}

impl Widget for HistoryChart<'_> {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        let area = area.intersection(buffer.area);
        if area.is_empty() {
            return;
        }
        let rows = usize::from(area.height);
        let columns = usize::from(area.width) * 2;
        for column in 0..area.width {
            let x = area.x + column;
            let first = usize::from(column) * 2;
            let pair = |history| {
                [
                    sample(history, first, columns),
                    sample(history, first + 1, columns),
                ]
            };
            let scale = |values: [usize; 2], height: usize| {
                values.map(|value| (value * height * 4).div_ceil(100))
            };
            match self {
                Self::Load {
                    colors,
                    samples,
                    thresholds,
                } => {
                    let values = pair(samples);
                    let dots = scale(values, rows);
                    let filled_rows = dots[0].max(dots[1]).div_ceil(4);
                    // Both halves share the highest reached color in each cell.
                    let bands = thresholds.bands(values[0].max(values[1]), rows, filled_rows);
                    draw_braille_column(buffer, x, area.bottom(), dots, |row| {
                        colors.load_graph[bands.zone(row)]
                    });
                }
                Self::Throughput {
                    colors,
                    primary,
                    secondary,
                } => {
                    let lower_rows = if secondary.is_empty() { 0 } else { rows / 2 };
                    let baseline = area.bottom() - lower_rows as u16;
                    let dots = scale(pair(primary), rows - lower_rows);
                    draw_braille_column(buffer, x, baseline, dots, |_| colors.traffic_graph[0]);
                    let [left, right] = scale(pair(secondary), lower_rows);
                    for row in 0..left.max(right).div_ceil(4) {
                        let dots = |height: usize| height.saturating_sub(row * 4).min(4);
                        let bits = BRAILLE_TOP[0][dots(left)] | BRAILLE_TOP[1][dots(right)];
                        paint_braille(
                            buffer,
                            x,
                            baseline + row as u16,
                            bits,
                            colors.traffic_graph[1],
                        );
                    }
                }
            }
        }
    }
}

// Each lookup adds the next adjacent dot from the corresponding edge.
const BRAILLE_BOTTOM: [[u8; 5]; 2] = [[0, 0x40, 0x44, 0x46, 0x47], [0, 0x80, 0xa0, 0xb0, 0xb8]];
const BRAILLE_TOP: [[u8; 5]; 2] = [[0, 0x01, 0x03, 0x07, 0x47], [0, 0x08, 0x18, 0x38, 0xb8]];

fn draw_braille_column(
    buffer: &mut Buffer,
    x: u16,
    bottom: u16,
    [left, right]: [usize; 2],
    color: impl Fn(usize) -> Color,
) {
    for row in 0..left.max(right).div_ceil(4) {
        let dots = |height: usize| height.saturating_sub(row * 4).min(4);
        let bits = BRAILLE_BOTTOM[0][dots(left)] | BRAILLE_BOTTOM[1][dots(right)];
        paint_braille(buffer, x, bottom - 1 - row as u16, bits, color(row));
    }
}

fn paint_braille(buffer: &mut Buffer, x: u16, y: u16, bits: u8, color: Color) {
    if bits != 0 {
        let glyph = char::from_u32(0x2800 + u32::from(bits)).expect("valid Braille pattern");
        buffer[(x, y)]
            .set_symbol(glyph.encode_utf8(&mut [0; 4]))
            .set_fg(color);
    }
}

pub struct LoadMeter<'a> {
    pub colors: &'a Palette,
    pub value: u8,
    pub thresholds: LoadThresholds,
    pub symbol: &'static str,
}

impl Widget for LoadMeter<'_> {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        let area = area.intersection(buffer.area);
        if area.is_empty() {
            return;
        }
        let value = usize::from(self.value.min(100));
        let width = usize::from(area.width);
        let filled = (value * width + 50) / 100;
        let bands = self.thresholds.bands(value, width, filled);
        for (index, x) in (area.x..area.right()).enumerate() {
            let color = if index < filled {
                self.colors.load_meter[bands.zone(index)]
            } else {
                self.colors.track
            };
            buffer[(x, area.y)].set_symbol(self.symbol).set_fg(color);
        }
    }
}

fn sample(history: &[u8], index: usize, columns: usize) -> usize {
    if history.is_empty() {
        return 0;
    }
    let start = index * history.len() / columns;
    if history.len() <= columns {
        return usize::from(history[start].min(100));
    }

    // Preserve the peak of each reduced time interval.
    let end = (index + 1) * history.len() / columns;
    usize::from(
        history[start..end]
            .iter()
            .copied()
            .max()
            .unwrap_or(0)
            .min(100),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{COMPUTE_LOAD, MEMORY_LOAD, Theme};

    #[test]
    fn rebinning_preserves_spikes_without_inventing_intermediate_values() {
        let history = [1, 90, 2, 3, 70, 4, 5];
        let resampled = |columns| {
            (0..columns)
                .map(|column| sample(&history, column, columns))
                .collect::<Vec<_>>()
        };
        assert_eq!(resampled(3), [90, 3, 70]);
        assert_eq!(resampled(7), history.map(usize::from));
        assert_eq!(resampled(1), [90]);
        assert_eq!(
            resampled(14),
            [1, 1, 90, 90, 2, 2, 3, 3, 70, 70, 4, 4, 5, 5]
        );
    }

    #[test]
    fn dense_braille_fills_both_halves_contiguously_and_keeps_peak_colors() {
        let area = Rect::new(0, 0, 1, 3);
        let mut buffer = Buffer::empty(area);
        for theme in [Theme::Norra, Theme::Nord, Theme::Ember] {
            let colors = theme.palette();

            HistoryChart::Load {
                colors,
                samples: &[100, 25],
                thresholds: COMPUTE_LOAD,
            }
            .render(area, &mut buffer);
            for (y, glyph, color) in [
                (0, "⡇", colors.load_graph[2]),
                (1, "⡇", colors.load_graph[1]),
                (2, "⣷", colors.load_graph[0]),
            ] {
                let cell = &buffer[(0, y)];
                assert_eq!(cell.symbol(), glyph);
                assert_eq!(cell.fg, color);
                assert_eq!(cell.bg, Color::Reset);
            }
        }
    }

    #[test]
    fn dense_braille_reflects_the_secondary_series_from_the_shared_edge() {
        let area = Rect::new(0, 0, 1, 3);
        let mut buffer = Buffer::empty(area);
        for theme in [Theme::Norra, Theme::Nord, Theme::Ember] {
            let colors = theme.palette();

            HistoryChart::Throughput {
                colors,
                primary: &[100, 25],
                secondary: &[25, 75],
            }
            .render(area, &mut buffer);
            assert_eq!(buffer[(0, 1)].symbol(), "⣧");
            assert_eq!(buffer[(0, 1)].fg, colors.load_graph[0]);
            assert_eq!(buffer[(0, 2)].symbol(), "⠹");
            assert_eq!(buffer[(0, 2)].fg, colors.traffic_graph[1]);
            assert_eq!(buffer[(0, 2)].bg, Color::Reset);
        }
    }

    #[test]
    fn meter_colors_start_at_memory_thresholds() {
        let area = Rect::new(0, 0, 100, 1);
        let mut buffer = Buffer::empty(area);
        for theme in [Theme::Norra, Theme::Nord, Theme::Ember] {
            let colors = theme.palette();

            LoadMeter {
                colors,
                value: 98,
                thresholds: MEMORY_LOAD,
                symbol: "▄",
            }
            .render(area, &mut buffer);
            assert_eq!(buffer[(79, 0)].fg, colors.load_meter[0]);
            assert_eq!(buffer[(80, 0)].fg, colors.load_meter[1]);
            assert_eq!(buffer[(94, 0)].fg, colors.load_meter[1]);
            assert_eq!(buffer[(95, 0)].fg, colors.load_meter[2]);
            assert_eq!(buffer[(98, 0)].fg, colors.track);
        }
    }
}
