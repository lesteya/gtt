//! Цвета интерфейса и диффа. Оттенки получаются смешиванием с фоном терминала.

use ratatui::style::{Color, Modifier, Style};

use crate::graph::palette::{self, Palette};

pub const DEFAULT_BG: [u8; 3] = [0x28, 0x2c, 0x34];

#[derive(Debug, Clone)]
pub struct Theme {
    pub bg: [u8; 3],
    /// Предполагаемый цвет текста терминала.
    pub fg: [u8; 3],
    pub light: bool,
    pub palette: Palette,
}

pub fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

pub fn rgb(c: [u8; 3]) -> Color {
    Color::Rgb(c[0], c[1], c[2])
}

const GREEN: [u8; 3] = [0x98, 0xc3, 0x79];
const RED: [u8; 3] = [0xe0, 0x6c, 0x75];
const BLUE: [u8; 3] = [0x61, 0xaf, 0xef];
const PURPLE: [u8; 3] = [0xc6, 0x78, 0xdd];
const YELLOW: [u8; 3] = [0xe5, 0xc0, 0x7b];
const ORANGE: [u8; 3] = [0xd1, 0x9a, 0x66];

impl Default for Theme {
    fn default() -> Self {
        Theme::new(None)
    }
}

impl Theme {
    pub fn new(bg: Option<[u8; 3]>) -> Theme {
        let bg = bg.unwrap_or(DEFAULT_BG);
        let light = palette::is_light(bg);
        let fg = if light {
            [0x38, 0x3a, 0x42]
        } else {
            [0xab, 0xb2, 0xbf]
        };
        Theme {
            bg,
            fg,
            light,
            palette: Palette::for_background(bg),
        }
    }

    fn accent(&self, c: [u8; 3]) -> [u8; 3] {
        if self.light {
            mix(c, [0, 0, 0], 0.35)
        } else {
            c
        }
    }

    pub fn tint(&self, t: f32) -> Color {
        rgb(mix(self.bg, self.fg, t))
    }

    pub fn selection(&self) -> Color {
        self.tint(0.17)
    }

    pub fn selection_inactive(&self) -> Color {
        self.tint(0.09)
    }

    pub fn border(&self) -> Style {
        Style::new().fg(self.tint(0.3))
    }

    pub fn border_focus(&self) -> Style {
        Style::new().fg(rgb(self.accent(BLUE)))
    }

    pub fn title(&self, focused: bool) -> Style {
        if focused {
            Style::new()
                .fg(rgb(self.accent(BLUE)))
                .add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(self.tint(0.6))
        }
    }

    pub fn dim(&self) -> Style {
        Style::new().fg(self.tint(0.55))
    }

    pub fn hash(&self) -> Style {
        Style::new().fg(rgb(self.accent(YELLOW)))
    }

    pub fn error(&self) -> Style {
        Style::new().fg(rgb(self.accent(RED)))
    }

    pub fn warning(&self) -> Style {
        Style::new().fg(rgb(self.accent(YELLOW)))
    }

    pub fn ok(&self) -> Style {
        Style::new().fg(rgb(self.accent(GREEN)))
    }

    fn chip(&self, c: [u8; 3]) -> Style {
        let c = self.accent(c);
        Style::new().fg(rgb(c)).bg(rgb(mix(self.bg, c, 0.2)))
    }

    pub fn chip_head(&self) -> Style {
        self.chip(ORANGE).add_modifier(Modifier::BOLD)
    }

    pub fn chip_local(&self) -> Style {
        self.chip(GREEN)
    }

    pub fn chip_remote(&self) -> Style {
        self.chip(PURPLE)
    }

    pub fn chip_tag(&self) -> Style {
        self.chip(YELLOW)
    }

    pub fn status_letter(&self, status: char) -> Style {
        let c = match status {
            'A' | '?' => GREEN,
            'D' => RED,
            'R' | 'C' => PURPLE,
            _ => BLUE,
        };
        Style::new().fg(rgb(self.accent(c)))
    }

    /// Фон строки сплита; на курсоре — насыщеннее.
    pub fn diff_bg(&self, kind: crate::diff::align::Kind, cursor: bool) -> Color {
        use crate::diff::align::Kind;
        let (c, t) = match kind {
            Kind::Equal => {
                return if cursor {
                    self.cursor_line()
                } else {
                    Color::Reset
                };
            }
            Kind::Insert => (GREEN, 0.2),
            Kind::Delete => (RED, 0.2),
            Kind::Modify => (BLUE, 0.17),
        };
        let t = if self.light { t + 0.05 } else { t };
        rgb(mix(
            self.bg,
            self.accent(c),
            if cursor { t + 0.14 } else { t },
        ))
    }

    pub fn hatch(&self) -> Style {
        Style::new().fg(self.tint(0.18))
    }

    pub fn line_number(&self) -> Style {
        Style::new().fg(self.tint(0.4))
    }

    pub fn cursor_line(&self) -> Color {
        self.tint(0.12)
    }
}
