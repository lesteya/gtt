//! Строка состояния: подсказки по клавишам, сообщения, индикатор загрузки.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;

use crate::ui::text::{truncate, width};
use crate::ui::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Default)]
pub struct Status {
    pub message: Option<(Level, String)>,
}

impl Status {
    pub fn info(&mut self, s: impl Into<String>) {
        self.message = Some((Level::Info, s.into()));
    }

    pub fn warn(&mut self, s: impl Into<String>) {
        self.message = Some((Level::Warning, s.into()));
    }

    pub fn error(&mut self, s: impl Into<String>) {
        self.message = Some((Level::Error, s.into()));
    }

    pub fn clear(&mut self) {
        self.message = None;
    }
}

/// `hints` — пары «клавиша — действие».
pub fn render(
    buf: &mut Buffer,
    area: Rect,
    status: &Status,
    hints: &[(&str, &str)],
    busy: bool,
    theme: &Theme,
) {
    let right = if busy { " Загрузка… " } else { "" };
    let room = (area.width as usize).saturating_sub(width(right) + 1);
    let line = match &status.message {
        Some((level, msg)) => {
            let style = match level {
                Level::Info => theme.ok(),
                Level::Warning => theme.warning(),
                Level::Error => theme.error(),
            };
            let one = msg.lines().collect::<Vec<_>>().join(" ⏎ ");
            Line::from(Span::styled(
                format!(" {}", truncate(&one, room.saturating_sub(1))),
                style,
            ))
        }
        None => {
            let mut spans = vec![Span::raw(" ")];
            let mut used = 1;
            for (k, v) in hints {
                let w = width(k) + width(v) + 4;
                if used + w > room {
                    break;
                }
                spans.push(Span::styled(*k, Style::new().fg(theme.tint(0.85))));
                spans.push(Span::styled(format!(" {v}   "), theme.dim()));
                used += w;
            }
            Line::from(spans)
        }
    };
    line.render(area, buf);
    if busy {
        let x = area.right().saturating_sub(width(right) as u16);
        buf.set_string(x, area.y, right, theme.warning());
    }
}
