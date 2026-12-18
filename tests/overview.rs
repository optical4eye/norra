mod fixtures;
use norra::{
    interaction::{VIEWS, View},
    metrics::{
        AppleHardware, CoreKind, CpuTier, DiskVolume, Gpu, Memory, MemoryPressure, Sensors,
        Snapshot,
    },
    overview::{self, Navigation, Overview},
    settings::{Display, Menu},
};
use ratatui::{Terminal, backend::TestBackend, style::Color};

const BACKGROUND: Color = Color::Rgb(10, 13, 14);
const PANEL: Color = Color::Rgb(18, 22, 23);
const PROCESS_PANEL: Color = Color::Rgb(15, 19, 22);
const PROCESS_STRIPE: Color = Color::Rgb(18, 22, 25);
const SECONDARY: Color = Color::Rgb(198, 204, 210);
const SELECTION: Color = Color::Rgb(30, 58, 41);
const PRIMARY: Color = Color::Rgb(118, 246, 156);
const WARNING: Color = Color::Rgb(243, 237, 84);
const PEAK: Color = Color::Rgb(233, 89, 73);
const LOAD_GRAPH: Color = Color::Rgb(114, 236, 149);
const TRAFFIC_OUT_GRAPH: Color = Color::Rgb(247, 242, 78);

fn render_live(frame: &mut ratatui::Frame, state: &Overview, metrics: &Snapshot) {
    overview::render_screen(frame, state, &Navigation::default(), Some(metrics));
}

fn render(width: u16, height: u16, state: Overview) -> String {
    render_navigation(width, height, &state, &Navigation::default())
}

fn render_navigation(width: u16, height: u16, state: &Overview, navigation: &Navigation) -> String {
    screen_with(
        width,
        height,
        state,
        navigation,
        Some(&fixtures::snapshot()),
    )
}

fn screen_with(
    width: u16,
    height: u16,
    state: &Overview,
    navigation: &Navigation,
    metrics: Option<&Snapshot>,
) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| overview::render_screen(frame, state, navigation, metrics))
        .unwrap();
    terminal
        .backend()
        .buffer()
        .content()
        .chunks(usize::from(width))
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn overview_state() -> Overview {
    Overview {
        gpu: true,
        selected: 0,
        help: None,
    }
}

#[test]
fn apfs_volumes_align_sizes_and_keep_mount_suffixes() {
    let snapshot = Snapshot {
        disk_volumes: vec![
            DiskVolume {
                mount: "/".into(),
                used_kib: 128 * 1024 * 1024,
                free_kib: 64 * 1024 * 1024,
                total_kib: 192 * 1024 * 1024,
            },
            DiskVolume {
                mount: format!("/System/Volumes/{}/Preboot", "Storage/".repeat(18)),
                used_kib: 17 * 1024,
                free_kib: 483 * 1024,
                total_kib: 500 * 1024,
            },
        ],
        ..Snapshot::default()
    };
    let state = overview_state();
    let navigation = Navigation {
        view: View::Disk,
        ..Navigation::default()
    };
    for (width, height) in [(80, 24), (160, 50)] {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| overview::render_screen(frame, &state, &navigation, Some(&snapshot)))
            .unwrap();
        let screen = terminal
            .backend()
            .buffer()
            .content()
            .chunks(usize::from(width))
            .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
            .collect::<Vec<_>>();
        let header = screen.iter().find(|row| row.contains("Capacity")).unwrap();
        let root = screen.iter().find(|row| row.contains("128G")).unwrap();
        let preboot = screen
            .iter()
            .find(|row| row.contains("…") && row.contains("/Preboot"))
            .unwrap();
        let end =
            |row: &str, text: &str| row[..row.find(text).unwrap() + text.len()].chars().count();
        for (label, large, small) in [
            ("Used", "128G", "17M"),
            ("Free", "64G", "483M"),
            ("Capacity", "192G", "500M"),
        ] {
            assert_eq!(end(header, label), end(root, large));
            assert_eq!(end(header, label), end(preboot, small));
        }
    }
}

#[test]
fn overview_keeps_processes_and_footer_visible() {
    for (width, height) in [(72, 22), (80, 24), (100, 30), (120, 40), (160, 50)] {
        let screen = render(width, height, overview_state());
        for text in [
            "norra", "CPU", "GPU", "Mem", "Swap", "Net", "Disk", "COMMAND", "Safari", "q Quit",
        ] {
            assert!(
                screen.contains(text),
                "{text} missing at {width}×{height}\n{screen}"
            );
        }
    }
}

#[test]
fn narrow_terminals_and_hidden_gpu() {
    assert!(render(15, 3, overview_state()).contains("Resize or q"));
    let hidden = render(
        80,
        24,
        Overview {
            gpu: false,
            ..overview_state()
        },
    );
    assert!(!hidden.contains("GPU"));
    assert!(hidden.contains("Safari"));
    assert!(render(52, 17, overview_state()).contains("COMMAND"));
}

#[test]
fn footer_and_help_show_only_available_shortcuts() {
    let screen = render(80, 24, overview_state());
    let footer = screen.lines().last().unwrap().trim();
    assert!(footer.starts_with("? Help"));
    assert!(footer.ends_with("q Quit"));
    assert_eq!(
        footer.split_whitespace().collect::<Vec<_>>(),
        [
            "?", "Help", "/", "Search", "s", "Sort", "k", "Signal", "v", "Views", ",", "Settings",
            "q", "Quit"
        ]
    );
    let screen = render(
        140,
        50,
        Overview {
            help: Some(0),
            ..overview_state()
        },
    );
    assert_eq!(screen.lines().last().unwrap().trim(), "Esc Close help");
    for label in [
        "Navigation",
        "Processes",
        "Application",
        "Home First row",
        "PgDn Page down",
        "k Signal",
        "q Quit",
    ] {
        assert!(screen.contains(label), "{label} missing\n{screen}");
    }
    let compact = render(
        16,
        4,
        Overview {
            help: Some(overview::help_scroll_limit(4)),
            ..overview_state()
        },
    );
    assert!(compact.contains("Esc Back"));
    assert!(compact.contains("Esc Close help"));
}

#[test]
fn views_and_settings_render_at_the_supported_terminal_sizes() {
    let state = overview_state();
    for (width, height) in [(80, 24), (100, 30), (120, 40), (140, 40), (160, 50)] {
        for (_, label, view) in VIEWS {
            let mut navigation = Navigation {
                view,
                ..Navigation::default()
            };
            let plain = render_navigation(width, height, &state, &navigation);
            assert!(!plain.contains("DEMO"));
            assert!(view == View::Overview || plain.lines().next().unwrap().contains(label));
            navigation.settings = Some(Menu::default());
            let screen = render_navigation(width, height, &state, &navigation);
            for label in [
                "Settings",
                "Background",
                "Refresh interval",
                "Reset to defaults",
                "Changes are saved automatically.",
            ] {
                assert!(
                    screen.contains(label),
                    "{label} missing at {width}×{height} in {}",
                    view.label()
                );
            }
            assert!(screen.lines().last().unwrap().contains("Esc Back"));
            navigation.settings.as_mut().unwrap().confirm_reset = true;
            let confirm = render_navigation(width, height, &state, &navigation);
            assert!(confirm.contains("Reset to defaults?"));
            assert!(confirm.lines().last().unwrap().contains("Esc Cancel"));
            navigation.settings = None;
            assert_eq!(render_navigation(width, height, &state, &navigation), plain);
        }
    }
}

#[test]
fn display_preferences_apply_to_overview_and_specialized_views() {
    let mut navigation = Navigation {
        display: Display {
            terminal_background: true,
            fahrenheit: true,
            cpu_cores: false,
            gpu: false,
            ..Display::default()
        },
        ..Navigation::default()
    };
    let state = overview_state();
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
    terminal
        .draw(|frame| overview::render_screen(frame, &state, &navigation, None))
        .unwrap();
    assert_eq!(terminal.backend().buffer()[(0, 0)].bg, Color::Reset);
    let render = |nav: &Navigation| render_navigation(120, 40, &state, nav);
    let overview = render(&navigation);
    assert!(overview.contains("108°F"));
    assert!(!overview.contains("P-cores"));
    assert!(!overview.contains("GPU"));

    navigation.view = View::Cpu;
    assert!(render(&navigation).contains("108°F"));
    assert!(!render(&navigation).contains("P-cores"));
    navigation.display.temperatures = false;
    assert!(!render(&navigation).contains("°F"));

    navigation.view = View::Gpu;
    assert!(render(&navigation).contains("GPU display is off"));
    navigation.display.gpu = true;
    assert!(render(&navigation).contains("10 cores"));
    assert!(!render(&navigation).contains("°F"));
}

#[test]
fn very_small_terminals_keep_the_process_table_usable() {
    for (width, height) in [(16, 4), (18, 4), (20, 6), (40, 10), (120, 16)] {
        let screen = render(width, height, overview_state());
        for text in ["norra", "COMMAND", "Safari", "Quit"] {
            assert!(
                screen.contains(text),
                "{text} missing at {width}×{height}\n{screen}"
            );
        }
    }

    let selected = render(
        16,
        4,
        Overview {
            selected: 8,
            ..overview_state()
        },
    );
    assert!(selected.contains("4482"));
    assert!(
        render(
            16,
            4,
            Overview {
                help: Some(0),
                ..overview_state()
            }
        )
        .contains("Close help")
    );
    let normal = screen_with(16, 4, &overview_state(), &Navigation::default(), None);
    assert!(normal.contains("Waiting"));
    assert!(!normal.contains("Safari"));
}

#[test]
fn missing_metrics_never_display_sample_data() {
    let screen = screen_with(120, 40, &overview_state(), &Navigation::default(), None);
    assert!(screen.contains("Waiting for metrics"));
    for text in ["DEMO", "Apple M4", "Safari", "19.8%", "12:48:32"] {
        assert!(!screen.contains(text));
    }
}

#[test]
fn cpu_scroll_keeps_tier_boundaries_and_clamps_to_the_last_core() {
    let snapshot = fixtures::snapshot();
    let limit = overview::cpu_rows(24, Some(&snapshot));
    assert_eq!(limit, 4);
    let render = |cpu_offset| {
        let nav = Navigation {
            view: View::Cpu,
            cpu_offset,
            ..Default::default()
        };
        screen_with(80, 24, &overview_state(), &nav, Some(&snapshot))
    };
    let bottom = render(limit);
    assert_eq!(bottom, render(usize::MAX));
    assert!(!bottom.contains("P2"));
    let mut rows = bottom.lines().skip_while(|line| !line.contains("P3"));
    for label in ["P3", "E-cores", "E0", "E1", "E2", "E3", "E4", "E5"] {
        assert!(
            rows.next().is_some_and(|line| line.contains(label)),
            "{label}"
        );
    }
}

#[test]
fn core_labels_are_stable_before_the_first_load_measurement() {
    let mut snapshot = fixtures::snapshot();
    let hardware = std::sync::Arc::get_mut(snapshot.apple.as_mut().unwrap()).unwrap();
    for tier in &mut hardware.cpu_tiers {
        tier.active_percent = None;
        tier.frequency_mhz = None;
        tier.cores.fill(None);
    }
    snapshot.cores = vec![(0, None)];
    for view in [View::Overview, View::Cpu] {
        let nav = Navigation {
            view,
            ..Default::default()
        };
        let screen = screen_with(160, 50, &overview_state(), &nav, Some(&snapshot));
        assert!(screen.contains("P0") && screen.contains("E0"));
        assert!(!screen.contains("C0"));
    }
    snapshot.apple = None;
    snapshot.cores[0].1 = Some(42);
    for view in [View::Overview, View::Cpu] {
        let nav = Navigation {
            view,
            ..Default::default()
        };
        let screen = screen_with(160, 50, &overview_state(), &nav, Some(&snapshot));
        assert!(screen.contains("C0"));
    }
}

#[test]
fn live_apple_hardware_populates_overview_cards() {
    let snapshot = Snapshot {
        ram: Some(Memory {
            total_kib: 8_388_608,
            used_kib: 4_194_304,
        }),
        apple: Some(std::sync::Arc::new(AppleHardware {
            fan_rpm: Vec::new(),
            chip_name: Some("Apple M4 Pro".to_owned()),
            uptime: Some(7930),
            cpu: Sensors {
                temperature_c: Some(48.0),
                frequency_mhz: Some(3020),
                power_w: None,
            },
            cpu_tiers: vec![
                CpuTier {
                    kind: CoreKind::Performance,
                    frequency_mhz: Some(3020),
                    active_percent: Some(90),
                    cores: vec![Some(90)],
                },
                CpuTier {
                    kind: CoreKind::Efficiency,
                    frequency_mhz: Some(2200),
                    active_percent: Some(12),
                    cores: vec![Some(12)],
                },
            ],
            gpu: Gpu {
                core_count: Some(20),
                active_percent: Some(76),
                history: vec![20, 42, 76],
                sensors: Sensors {
                    temperature_c: Some(57.0),
                    frequency_mhz: Some(1400),
                    power_w: Some(5.2),
                },
            },
            memory_pressure: Some(MemoryPressure::Warning),
        })),
        ..Snapshot::default()
    };
    let state = overview_state();
    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    terminal
        .draw(|frame| render_live(frame, &state, &snapshot))
        .unwrap();
    let screen = terminal
        .backend()
        .buffer()
        .content()
        .chunks(140)
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    for text in [
        "Apple M4 Pro",
        "up 2h 12m",
        "48°C",
        "3.02 GHz",
        "P-cores (1)   90%",
        "E-cores (1)   12%",
        "GPU  76%  20 cores",
        "57°C",
        "1.40 GHz",
        "5.2 W",
        "Pressure: Warning",
    ] {
        assert!(screen.contains(text), "{text} missing\n{screen}");
    }
    assert!(!screen.contains("Cores  N/A") && !screen.contains("0.0 W"));
}

#[test]
fn selected_process_is_visible_after_scrolling() {
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    let state = Overview {
        selected: 8,
        ..overview_state()
    };
    terminal
        .draw(|frame| render_live(frame, &state, &fixtures::snapshot()))
        .unwrap();
    let buffer = terminal.backend().buffer();
    let row = buffer
        .content()
        .chunks(80)
        .find(|row| {
            row.iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
                .contains("4482")
        })
        .unwrap();
    assert_eq!(row[3].bg, SELECTION);
    assert_eq!(row[76].bg, row[3].bg);
    assert_eq!(row[0].bg, BACKGROUND);
}

#[test]
fn throughput_charts_stack_both_colors_without_gaps() {
    let width = 160;
    let mut terminal = Terminal::new(TestBackend::new(width, 50)).unwrap();
    terminal
        .draw(|frame| render_live(frame, &overview_state(), &fixtures::snapshot()))
        .unwrap();
    let buffer = terminal.backend().buffer();
    let rows: Vec<_> = buffer.content().chunks(usize::from(width)).collect();
    for title in ["Network  en0", "Disk  disk0"] {
        let header: Vec<_> = title.chars().collect();
        let (y, x) = rows
            .iter()
            .enumerate()
            .find_map(|(y, row)| {
                row.windows(header.len())
                    .position(|cells| {
                        cells
                            .iter()
                            .zip(&header)
                            .all(|(cell, ch)| cell.symbol().starts_with(*ch))
                    })
                    .map(|x| (y, x))
            })
            .unwrap();
        let end = (x..usize::from(width))
            .find(|x| rows[y + 2][*x].bg == BACKGROUND)
            .unwrap();
        let mut upper_peak = false;
        let mut lower_peak = false;
        for x in x..end {
            for (peak, base, color, mask) in [
                (y + 2, y + 3, LOAD_GRAPH, &mut upper_peak),
                (y + 5, y + 4, TRAFFIC_OUT_GRAPH, &mut lower_peak),
            ] {
                if rows[peak][x].symbol() == " " {
                    continue;
                }
                let bits = |row: usize| rows[row][x].symbol().chars().next().unwrap() as u32 & 0xff;
                assert_eq!(rows[peak][x].fg, color);
                assert_eq!(rows[base][x].fg, color);
                assert_eq!(rows[peak][x].bg, PANEL);
                for half in [0x47, 0xb8] {
                    if bits(peak) & half != 0 {
                        assert_eq!(bits(base) & half, half, "Gap at {x} in {title}");
                    }
                }
                *mask = true;
            }
        }
        assert!(upper_peak && lower_peak, "{title} should fill both sides");
    }
}

#[test]
fn displayed_load_percentages_use_the_metric_thresholds() {
    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    let matches_color = |terminal: &Terminal<TestBackend>, text: &str, color| {
        terminal
            .backend()
            .buffer()
            .content()
            .windows(text.len())
            .any(|window| {
                window.iter().map(|cell| cell.symbol()).collect::<String>() == text
                    && window.iter().all(|cell| cell.fg == color)
            })
    };
    terminal
        .draw(|frame| render_live(frame, &overview_state(), &fixtures::snapshot()))
        .unwrap();
    assert!(matches_color(&terminal, "28%", PRIMARY));
    assert!(matches_color(&terminal, "54%", PRIMARY));
    assert!(matches_color(&terminal, "8%", PRIMARY));
    let rows: Vec<_> = terminal.backend().buffer().content().chunks(140).collect();
    let (y, x) = rows
        .iter()
        .enumerate()
        .find_map(|(y, row)| {
            row.windows(4)
                .position(|cells| {
                    cells
                        .iter()
                        .map(|cell| cell.symbol())
                        .eq(["S", "w", "a", "p"])
                })
                .map(|x| (y, x - 2))
        })
        .unwrap();
    assert_eq!(rows[y + 2][x].symbol(), "▇");
    assert_eq!(rows[y + 2][x].fg, Color::Rgb(114, 250, 153));
    let state = overview_state();
    let snapshot = Snapshot {
        cores: vec![(0, Some(76)), (1, Some(94))],
        ram: Some(Memory {
            used_kib: 860,
            total_kib: 1000,
        }),
        ..Snapshot::default()
    };
    terminal
        .draw(|frame| render_live(frame, &state, &snapshot))
        .unwrap();
    assert!(matches_color(&terminal, "76%", WARNING));
    assert!(matches_color(&terminal, "94%", PEAK));
    assert!(matches_color(&terminal, "86%", WARNING));
}

#[test]
fn process_memory_and_io_have_separate_values() {
    for (width, height) in [(80, 24), (120, 40), (140, 40), (160, 50)] {
        let screen = render(width, height, overview_state());
        let header = screen
            .lines()
            .find(|line| line.contains("COMMAND"))
            .unwrap();
        assert!(header.split_whitespace().any(|label| label == "MEM%"));
        assert!(header.split_whitespace().any(|label| label == "MEM"));
        assert!(header.contains("IO R/W"));
        let safari = screen.lines().find(|line| line.contains("Safari")).unwrap();
        let expected = "1.3G";
        assert_eq!(
            safari.split_whitespace().collect::<Vec<_>>().join(" "),
            format!("▸ 42137 user 12.8 8.2 {expected} 1.2M/64K 1:23:45 Safari")
        );
    }

    let screen = render(160, 50, overview_state());
    let window_server = screen
        .lines()
        .find(|line| line.contains("WindowServer"))
        .unwrap();
    assert_eq!(
        window_server
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        "398 _windowserver 6.4 4.9 803M 24K/8K 0:42:17 WindowServer"
    );
}

#[test]
fn overview_uses_two_rows_of_filled_cards_and_process_counts() {
    for (width, height) in [(100, 30), (120, 40), (140, 40), (160, 50)] {
        let screen = render(width, height, overview_state());
        let rows: Vec<_> = screen.lines().collect();
        let top = rows
            .iter()
            .position(|row| row.contains("CPU") && row.contains("P-cores"))
            .unwrap();
        let resources = rows
            .iter()
            .position(|row| {
                ["GPU", "Memory", "Swap", "Network", "Disk"]
                    .iter()
                    .all(|label| row.contains(label))
            })
            .unwrap();
        let counts = rows
            .iter()
            .position(|row| {
                row.contains("Processes 10")
                    && row.contains("Threads 1847")
                    && row.contains("Running 4")
            })
            .unwrap();
        let table = rows.iter().position(|row| row.contains("COMMAND")).unwrap();
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| render_live(frame, &overview_state(), &fixtures::snapshot()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let filled: Vec<Vec<bool>> = buffer
            .content()
            .chunks(usize::from(width))
            .map(|row| row.iter().map(|cell| cell.bg != BACKGROUND).collect())
            .collect();
        for (first, next, count) in [
            (top, resources, 2),
            (resources, counts, 5),
            (table, rows.len(), 1),
        ] {
            let edge = &filled[first];
            assert_eq!(
                edge.windows(2).filter(|pair| !pair[0] && pair[1]).count(),
                count
            );
            assert_eq!(
                edge.windows(3)
                    .filter(|cells| *cells == [true, false, true])
                    .count(),
                count - 1
            );
            let last = first
                + filled[first..next]
                    .iter()
                    .rposition(|row| row.iter().any(|&cell| cell))
                    .unwrap();
            for middle in &filled[first..=last] {
                assert_eq!(middle, edge, "Interrupted card edge at {width}×{height}");
            }
        }
        assert!(top < resources && resources < counts && counts < table);
        for boundary in [resources, counts] {
            assert!(filled[boundary - 2].iter().any(|&cell| cell));
            assert!(filled[boundary - 1].iter().all(|&cell| !cell));
        }
        let core_start = filled[top]
            .windows(2)
            .enumerate()
            .filter(|(_, cells)| *cells == [false, true])
            .nth(1)
            .unwrap()
            .0
            + 1;
        let efficiency = rows.iter().position(|row| row.contains("E-cores")).unwrap();
        assert!(
            rows[efficiency - 1]
                .chars()
                .skip(core_start)
                .all(|ch| ch == ' ')
        );
        assert!(
            rows[resources - 2]
                .chars()
                .take(core_start)
                .all(|ch| ch == ' ')
        );
        let gpu_end = filled[resources]
            .iter()
            .skip(1)
            .position(|&cell| !cell)
            .unwrap()
            + 1;
        assert!(rows[counts - 2].chars().take(gpu_end).all(|ch| ch == ' '));
        assert_eq!(
            rows[resources + 2]
                .split_whitespace()
                .filter(|word| word.starts_with('▇'))
                .count(),
            2
        );
        let x = width - 3;
        assert_eq!(buffer[(x, table as u16 + 1)].bg, SELECTION);
        assert_eq!(buffer[(x, table as u16 + 2)].bg, PROCESS_STRIPE);
        assert_eq!(buffer[(x, table as u16 + 3)].bg, PROCESS_PANEL);
        assert!(screen.contains("E-cores (6)"));
        assert!(screen.contains("Load 1.24"));
        if width >= 120 {
            assert!(screen.contains("E5"));
            assert!(screen.contains("Pressure: Normal"));
            assert!(rows[resources].contains("GPU  42%  10 cores"));
            assert_eq!(screen.matches("Apple M4").count(), 1);
            for temperature in ["42°C", "54°C"] {
                assert!(
                    buffer
                        .content()
                        .windows(temperature.chars().count())
                        .any(|cells| {
                            cells.iter().map(|cell| cell.symbol()).collect::<String>()
                                == temperature
                                && cells.iter().all(|cell| cell.fg == SECONDARY)
                        })
                );
            }
        }
        assert!(!screen.contains("╭") && !screen.contains("VRAM"));
    }
}

#[test]
fn dangerous_actions_and_unavailable_metrics_have_visible_feedback() {
    use norra::process_ui::Modal;
    let snapshot = fixtures::snapshot();
    let mut nav = Navigation::default();
    let state = overview_state();
    let plain = render_navigation(140, 40, &state, &nav);
    assert!(plain.contains("Enter Details"));
    assert!(render_navigation(80, 24, &state, &nav).contains("View all cores"));
    nav.processes.modal = Some(Modal::Signal {
        target: snapshot.processes[0].target(),
        force: true,
    });
    let screen = render_navigation(80, 24, &state, &nav);
    for text in [
        "User: user",
        "▸ SIGKILL",
        "Unsaved work may be lost.",
        "Esc Cancel",
    ] {
        assert!(screen.contains(text), "{screen}");
    }
    assert!(render_navigation(40, 8, &state, &nav).contains("Resize or Esc"));
    nav.processes.modal = None;
    nav.metrics_unavailable = true;
    assert!(render_navigation(80, 24, &state, &nav).contains("Metrics unavailable"));
}

#[test]
fn unicode_queries_and_missing_sensors_fit_the_screen() {
    let mut nav = Navigation::default();
    nav.processes.query = "測試🚀".repeat(75);
    nav.processes.previous_query = Some(String::new());
    let mut snapshot = fixtures::snapshot();
    snapshot.processes[0].command = nav.processes.query.clone();
    let render =
        |nav: &Navigation, m: &Snapshot| screen_with(80, 24, &overview_state(), nav, Some(m));
    let tiny = screen_with(16, 4, &overview_state(), &nav, Some(&snapshot));
    assert!(tiny.contains("Search:"));
    let screen = render(&nav, &snapshot);
    assert!(
        screen
            .lines()
            .any(|row| row.contains("Search:") && row.contains('_'))
    );
    snapshot.apple = None;
    nav.processes.previous_query = None;
    nav.view = View::Gpu;
    assert!(render(&nav, &snapshot).contains("GPU counters unavailable"));
}

#[test]
fn history_uses_actual_sample_times_across_interval_changes() {
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let mut snapshot = fixtures::snapshot();
    snapshot.sample_times = [7, 2, 1, 0].map(|s| now - Duration::from_secs(s)).to_vec();
    let nav = Navigation {
        view: View::Cpu,
        ..Default::default()
    };
    assert!(screen_with(80, 24, &overview_state(), &nav, Some(&snapshot)).contains("Last 7s"));
}

#[test]
fn repeated_resizes_restore_each_view_without_stale_cells() {
    let snapshot = fixtures::snapshot();
    let state = overview_state();
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
    for (_, label, view) in VIEWS {
        let nav = Navigation {
            view,
            ..Default::default()
        };
        let draw = |frame: &mut ratatui::Frame| {
            overview::render_screen(frame, &state, &nav, Some(&snapshot))
        };
        terminal.draw(draw).unwrap();
        let original = terminal.backend().buffer().clone();
        for (width, height) in [
            (72, 22),
            (1, 1),
            (80, 24),
            (15, 3),
            (160, 50),
            (71, 21),
            (120, 40),
        ] {
            terminal.backend_mut().resize(width, height);
            terminal.draw(draw).unwrap();
            assert_eq!(
                terminal.backend().buffer().content().len(),
                usize::from(width) * usize::from(height)
            );
        }
        assert_eq!(terminal.backend().buffer(), &original, "{label}");
    }
}

#[test]
fn overview_fan_speeds_include_zero_and_disappear_without_sensors() {
    let mut snapshot = fixtures::snapshot();
    let nav = Navigation::default();
    for speeds in [vec![0], vec![1320, 1450], vec![]] {
        std::sync::Arc::get_mut(snapshot.apple.as_mut().unwrap())
            .unwrap()
            .fan_rpm = speeds.clone();
        for (w, h) in [(72, 22), (120, 40), (40, 10)] {
            let screen = screen_with(w, h, &overview_state(), &nav, Some(&snapshot));
            assert!(screen.contains("CPU") && screen.contains("20"));
            match speeds.len() {
                0 => assert!(!screen.contains("RPM") && !screen.contains("Fan ")),
                1 => assert!(screen.contains("Fan 0 RPM")),
                _ => assert!(screen.contains("Fan 1320/1450 RPM")),
            }
        }
    }
}

#[test]
fn tree_indentation_and_collapsing_work_in_both_process_tables() {
    let mut snapshot = fixtures::snapshot();
    snapshot.processes[1].parent_pid = snapshot.processes[0].id.pid;
    let mut nav = Navigation::default();
    nav.processes.toggle_tree();
    for view in [View::Overview, View::Processes] {
        nav.view = view;
        let screen = screen_with(120, 40, &overview_state(), &nav, Some(&snapshot));
        assert!(screen.contains("TREE") && screen.contains("▾ Safari"));
        assert!(screen.contains("└ WindowServer"));
        nav.processes.set_expanded(&snapshot, 0, false);
        let screen = screen_with(120, 40, &overview_state(), &nav, Some(&snapshot));
        assert!(screen.contains("▸ Safari") && !screen.contains("WindowServer"));
        nav.processes.set_expanded(&snapshot, 0, true);
    }
}

#[test]
fn compact_mode_preserves_load_traffic_and_processes() {
    let state = overview_state();
    let mut nav = Navigation::default();
    for (w, h) in [(40, 10), (71, 22), (120, 16)] {
        let screen = render_navigation(w, h, &state, &nav);
        for label in ["CPU 20%", "Mem 54%", "GPU 42%", "Net ↓", "Disk R", "Safari"] {
            assert!(
                screen.contains(label),
                "{label} missing at {w}x{h}\\n{screen}"
            );
        }
        assert!(!screen.contains("P-cores"));
    }
    nav.display.gpu = false;
    assert!(!render_navigation(40, 10, &state, &nav).contains("GPU"));
    nav.display.gpu = true;
    for (view, needle) in [
        (View::Cpu, "20%"),
        (View::Memory, "54%"),
        (View::Gpu, "42%"),
        (View::Network, "↓"),
        (View::Disk, "R36M"),
        (View::Processes, "Safari"),
    ] {
        nav.view = view;
        assert!(
            render_navigation(16, 5, &state, &nav).contains(needle),
            "{view:?}"
        );
    }
}
