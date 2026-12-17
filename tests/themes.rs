mod fixtures;

use norra::{
    Theme,
    interaction::VIEWS,
    overview::{self, Navigation, Overview},
    process_ui::Modal,
    settings::Menu,
};
use ratatui::{Terminal, backend::TestBackend, buffer::Buffer, style::Color};

const NORD: [u32; 12] = [
    0x20252E, 0x2B303B, 0xECEFF4, 0x88C0D0, 0xD8DEE9, 0xA5B0C2, 0x4C566A, 0x434C5E, 0x354956,
    0x303642, 0xEBCB8B, 0xBF616A,
];
const EMBER: [u32; 12] = [
    0x100E0D, 0x1C1916, 0xEDE4D9, 0xDDA66B, 0xD4C5B5, 0xADA096, 0x494039, 0x38312B, 0x403020,
    0x221E1A, 0xF2D675, 0xE57373,
];

fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

// Norra uses distinct shades for its panels, graphs and meter bands.
fn translated(original: Color, palette: &[u32; 12]) -> Color {
    let Color::Rgb(r, g, b) = original else {
        return original;
    };
    let index = match u32::from_be_bytes([0, r, g, b]) {
        0x0A0D0E => 0,
        0x121617 | 0x111617 | 0x0F1316 => 1,
        0xFEFEFF => 2,
        0x76F69C | 0x72EC95 | 0x72FA99 => 3,
        0xC6CCD2 => 4,
        0xB0B6BD => 5,
        0x5B6163 => 6,
        0x32373A => 7,
        0x1E3A29 => 8,
        0x121619 => 9,
        0xF3ED54 | 0xEAE047 | 0xFCF965 | 0xF7F24E => 10,
        0xE95949 => 11,
        other => panic!("Unexpected Norra color {other:06X}"),
    };
    rgb(palette[index])
}

fn screen(nav: &Navigation, help: bool) -> Buffer {
    let mut snapshot = fixtures::snapshot();
    snapshot.cpu_percent = Some(90);
    snapshot.processes[0].cpu_percent = Some(90.0);
    snapshot.processes[1].cpu_percent = Some(70.0);
    snapshot.ram.as_mut().unwrap().used_kib = 16 * 1048576 * 96 / 100;
    let state = Overview {
        gpu: true,
        selected: 0,
        help: help.then_some(0),
    };
    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    terminal
        .draw(|frame| overview::render_screen(frame, &state, nav, Some(&snapshot)))
        .unwrap();
    terminal.backend().buffer().clone()
}

fn check(nav: &mut Navigation, help: bool) {
    nav.display.theme = Theme::Norra;
    let original = screen(nav, help);
    for (theme, palette) in [(Theme::Nord, NORD), (Theme::Ember, EMBER)] {
        nav.display.theme = theme;
        let actual = screen(nav, help);
        for (i, (a, b)) in original.content().iter().zip(actual.content()).enumerate() {
            assert_eq!(
                b.fg,
                translated(a.fg, &palette),
                "{theme:?} foreground at {i}"
            );
            assert_eq!(
                b.bg,
                translated(a.bg, &palette),
                "{theme:?} background at {i}"
            );
            assert_eq!(a.modifier, b.modifier);
            if nav.settings.as_ref().is_none_or(|menu| menu.confirm_reset) {
                assert_eq!(a.symbol(), b.symbol(), "{theme:?} layout at {i}");
            }
        }
    }
}

#[test]
fn all_views_and_dialogs_use_the_selected_palette() {
    let mut nav = Navigation::default();
    for (_, _, view) in VIEWS {
        nav.view = view;
        check(&mut nav, false);
    }
    check(&mut nav, true);
    nav.menu = Some(3);
    check(&mut nav, false);
    nav.menu = None;
    nav.display.terminal_background = true;
    nav.settings = Some(Menu {
        cursor: 1,
        confirm_reset: false,
    });
    check(&mut nav, false);
    nav.settings.as_mut().unwrap().confirm_reset = true;
    check(&mut nav, false);
    nav.settings = None;
    nav.display.terminal_background = false;
    let target = fixtures::snapshot().processes[0].target();
    for modal in [
        Modal::Sort {
            cursor: 1,
            descending: false,
        },
        Modal::Columns(1),
        Modal::Signal {
            target: target.clone(),
            force: false,
        },
        Modal::Signal {
            target: target.clone(),
            force: true,
        },
        Modal::Details {
            target,
            details: Default::default(),
        },
        Modal::Message("Cannot save preferences".into()),
    ] {
        nav.processes.modal = Some(modal);
        check(&mut nav, false);
    }
    nav.processes.modal = None;
    nav.processes.previous_query = Some(String::new());
    check(&mut nav, false);
}

#[test]
fn terminal_background_preserves_card_and_row_colors() {
    let mut nav = Navigation::default();
    nav.display.terminal_background = true;
    for (theme, palette) in [(Theme::Nord, NORD), (Theme::Ember, EMBER)] {
        nav.display.theme = theme;
        let buffer = screen(&nav, false);
        assert_eq!(buffer[(0, 0)].bg, Color::Reset);
        let rows: Vec<_> = buffer.content().chunks(140).collect();
        let header = rows
            .iter()
            .position(|row| {
                row.iter()
                    .map(|c| c.symbol())
                    .collect::<String>()
                    .contains("COMMAND")
            })
            .unwrap();
        for (offset, role) in [(1, 8), (2, 9), (3, 1)] {
            assert_eq!(rows[header + offset][3].bg, rgb(palette[role]));
        }
        for (offset, role) in [(1, 11), (2, 10), (3, 3)] {
            assert!(
                rows[header + offset]
                    .iter()
                    .any(|c| c.fg == rgb(palette[role]))
            );
        }
    }
}
