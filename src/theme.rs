use ratatui::style::{Color, Modifier, Style};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Theme {
    #[default]
    Norra,
    Nord,
    Ember,
}

impl Theme {
    pub fn key(self) -> &'static str {
        match self {
            Self::Norra => "norra",
            Self::Nord => "nord",
            Self::Ember => "ember",
        }
    }

    pub(crate) fn cycle(self, forward: bool) -> Self {
        match (self, forward) {
            (Self::Norra, true) | (Self::Ember, false) => Self::Nord,
            (Self::Nord, true) | (Self::Norra, false) => Self::Ember,
            (Self::Ember, true) | (Self::Nord, false) => Self::Norra,
        }
    }

    pub(crate) fn palette(self) -> &'static Palette {
        match self {
            Self::Norra => &NORRA,
            Self::Nord => &NORD,
            Self::Ember => &EMBER,
        }
    }
}

pub(crate) struct Palette {
    pub background: Color,
    pub panel: Color,
    pub compute_panel: Color,
    pub process_panel: Color,
    pub process_stripe: Color,
    pub foreground: Color,
    pub primary: Color,
    pub secondary: Color,
    pub muted: Color,
    pub separator: Color,
    pub track: Color,
    pub selection: Color,
    pub warning: Color,
    pub peak: Color,
    pub load_graph: [Color; 3],
    pub load_meter: [Color; 3],
    pub traffic_values: [Color; 2],
    pub traffic_graph: [Color; 2],
}

impl Palette {
    pub fn base(&self) -> Style {
        Style::new().fg(self.foreground).bg(self.background)
    }
    pub fn label(&self) -> Style {
        Style::new()
            .fg(self.foreground)
            .add_modifier(Modifier::BOLD)
    }
    pub fn value(&self) -> Style {
        Style::new().fg(self.primary).add_modifier(Modifier::BOLD)
    }
}

const fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const NORRA: Palette = {
    let panel = rgb(0x121617);
    let primary = rgb(0x76F69C);
    let warning = rgb(0xF3ED54);
    let peak = rgb(0xE95949);
    Palette {
        background: rgb(0x0A0D0E),
        panel,
        foreground: rgb(0xFEFEFF),
        primary,
        secondary: rgb(0xC6CCD2),
        muted: rgb(0xB0B6BD),
        separator: rgb(0x5B6163),
        track: rgb(0x32373A),
        selection: rgb(0x1E3A29),
        process_stripe: rgb(0x121619),
        warning,
        peak,
        compute_panel: rgb(0x111617),
        process_panel: rgb(0x0F1316),
        load_graph: [rgb(0x72EC95), rgb(0xEAE047), peak],
        load_meter: [rgb(0x72FA99), rgb(0xFCF965), peak],
        traffic_values: [primary, warning],
        traffic_graph: [rgb(0x72EC95), rgb(0xF7F24E)],
    }
};

const NORD: Palette = {
    let panel = rgb(0x2B303B);
    let primary = rgb(0x88C0D0);
    let warning = rgb(0xEBCB8B);
    let peak = rgb(0xBF616A);
    Palette {
        background: rgb(0x20252E),
        panel,
        foreground: rgb(0xECEFF4),
        primary,
        secondary: rgb(0xD8DEE9),
        muted: rgb(0xA5B0C2),
        separator: rgb(0x4C566A),
        track: rgb(0x434C5E),
        selection: rgb(0x354956),
        process_stripe: rgb(0x303642),
        warning,
        peak,
        compute_panel: panel,
        process_panel: panel,
        load_graph: [primary, warning, peak],
        load_meter: [primary, warning, peak],
        traffic_values: [primary, warning],
        traffic_graph: [primary, warning],
    }
};

const EMBER: Palette = {
    let panel = rgb(0x1C1916);
    let primary = rgb(0xDDA66B);
    let warning = rgb(0xF2D675);
    let peak = rgb(0xE57373);
    Palette {
        background: rgb(0x100E0D),
        panel,
        foreground: rgb(0xEDE4D9),
        primary,
        secondary: rgb(0xD4C5B5),
        muted: rgb(0xADA096),
        separator: rgb(0x494039),
        track: rgb(0x38312B),
        selection: rgb(0x403020),
        process_stripe: rgb(0x221E1A),
        warning,
        peak,
        compute_panel: panel,
        process_panel: panel,
        load_graph: [primary, warning, peak],
        load_meter: [primary, warning, peak],
        traffic_values: [primary, warning],
        traffic_graph: [primary, warning],
    }
};

#[derive(Clone, Copy)]
pub struct LoadThresholds {
    high: usize,
    peak: usize,
}

pub const COMPUTE_LOAD: LoadThresholds = LoadThresholds { high: 70, peak: 90 };
pub const MEMORY_LOAD: LoadThresholds = LoadThresholds { high: 80, peak: 95 };
pub const INFORMATIONAL_LOAD: LoadThresholds = LoadThresholds {
    high: 101,
    peak: 102,
};

impl LoadThresholds {
    pub(crate) fn color(self, colors: &Palette, value: f64) -> Color {
        self.color_with_normal(colors, value, colors.primary)
    }

    pub(crate) fn color_with_normal(self, colors: &Palette, value: f64, normal: Color) -> Color {
        if value >= self.peak as f64 {
            colors.peak
        } else if value >= self.high as f64 {
            colors.warning
        } else {
            normal
        }
    }

    pub fn bands(self, value: usize, capacity: usize, filled: usize) -> LoadBands {
        let boundary = |threshold: usize| (capacity * threshold + 50) / 100;
        // Keep at least one rendering unit for each reached band.
        let peak = if value >= self.peak {
            boundary(self.peak).min(filled.saturating_sub(1))
        } else {
            filled
        };
        let high = if value >= self.high {
            boundary(self.high)
                .min(peak.saturating_sub(1))
                .max(1)
                .min(peak)
        } else {
            filled
        };
        LoadBands { high, peak }
    }
}

pub struct LoadBands {
    high: usize,
    peak: usize,
}

impl LoadBands {
    pub fn zone(&self, position: usize) -> usize {
        if position >= self.peak {
            2
        } else if position >= self.high {
            1
        } else {
            0
        }
    }
}
