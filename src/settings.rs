use ratatui::style::{Color, Style};

use crate::Theme;

pub const REFRESH_INTERVALS: [u64; 4] = [500, 1000, 2000, 5000];

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Display {
    pub theme: Theme,
    pub terminal_background: bool,
    pub refresh_ms: u64,
    pub fahrenheit: bool,
    pub temperatures: bool,
    pub cpu_cores: bool,
    pub gpu: bool,
}

impl Default for Display {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            terminal_background: false,
            refresh_ms: 1000,
            fahrenheit: false,
            temperatures: true,
            cpu_cores: true,
            gpu: true,
        }
    }
}

impl Display {
    pub fn base(self) -> Style {
        let base = self.theme.palette().base();
        if self.terminal_background {
            base.bg(Color::Reset)
        } else {
            base
        }
    }

    pub fn temperature(self, celsius: Option<f32>) -> Option<String> {
        if !self.temperatures {
            return None;
        }
        celsius.map(|value| {
            if self.fahrenheit {
                format!("{:.0}°F", value * 1.8 + 32.0)
            } else {
                format!("{value:.0}°C")
            }
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Background,
    Theme,
    Refresh,
    TemperatureUnit,
    Temperatures,
    CpuCores,
    Gpu,
    Reset,
}

impl Setting {
    pub const ALL: [Self; 8] = [
        Self::Background,
        Self::Theme,
        Self::Refresh,
        Self::TemperatureUnit,
        Self::Temperatures,
        Self::CpuCores,
        Self::Gpu,
        Self::Reset,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Background => "Background",
            Self::Theme => "Theme",
            Self::Refresh => "Refresh interval",
            Self::TemperatureUnit => "Temperature unit",
            Self::Temperatures => "Show temperatures",
            Self::CpuCores => "Show CPU cores",
            Self::Gpu => "Show GPU",
            Self::Reset => "Reset to defaults",
        }
    }

    pub fn value(self, display: Display) -> &'static str {
        let toggle = |enabled| if enabled { "On" } else { "Off" };
        match self {
            Self::Background if display.terminal_background => "Terminal",
            Self::Background => match display.theme {
                Theme::Norra => "Norra",
                Theme::Nord => "Nord",
                Theme::Ember => "Ember",
            },
            Self::Theme => match display.theme {
                Theme::Norra => "‹ Norra ›",
                Theme::Nord => "‹ Nord  ›",
                Theme::Ember => "‹ Ember ›",
            },
            Self::Refresh => match display.refresh_ms {
                500 => "0.5 sec",
                2000 => "2 sec",
                5000 => "5 sec",
                _ => "1 sec",
            },
            Self::TemperatureUnit if display.fahrenheit => "°F",
            Self::TemperatureUnit => "°C",
            Self::Temperatures => toggle(display.temperatures),
            Self::CpuCores => toggle(display.cpu_cores),
            Self::Gpu => toggle(display.gpu),
            Self::Reset => "",
        }
    }

    pub fn change(self, display: &mut Display, forward: bool) {
        match self {
            Self::Background => display.terminal_background ^= true,
            Self::Theme => display.theme = display.theme.cycle(forward),
            Self::Refresh => {
                let index = REFRESH_INTERVALS
                    .iter()
                    .position(|&value| value == display.refresh_ms)
                    .unwrap_or(1);
                let last = REFRESH_INTERVALS.len() - 1;
                let next = if forward {
                    (index + 1) % (last + 1)
                } else {
                    (index + last) % (last + 1)
                };
                display.refresh_ms = REFRESH_INTERVALS[next];
            }
            Self::TemperatureUnit => display.fahrenheit ^= true,
            Self::Temperatures => display.temperatures ^= true,
            Self::CpuCores => display.cpu_cores ^= true,
            Self::Gpu => display.gpu ^= true,
            Self::Reset => {}
        }
    }
}

#[derive(Default)]
pub struct Menu {
    pub cursor: usize,
    pub confirm_reset: bool,
}
