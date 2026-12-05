//! Попапы поверх экрана: меню, диалог с вариантами, ввод строки.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Widget, Wrap};

use crate::ui::text::{truncate, width};
use crate::ui::theme::Theme;

/// Прямоугольник по центру `area`.
pub fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

fn frame<'a>(title: &'a str, theme: &Theme) -> Block<'a> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme.border_focus())
        .title(Line::styled(format!(" {title} "), theme.title(true)))
}

/// Меню или диалог: необязательный текст сверху и пункты с курсором.
pub fn render_choice(
    buf: &mut Buffer,
    area: Rect,
    title: &str,
    body: &[String],
    items: &[String],
    cursor: usize,
    theme: &Theme,
) {
    let inner_w = items
        .iter()
        .chain(body.iter())
        .map(|s| width(s) + 4)
        .chain([width(title) + 4, 30])
        .max()
        .unwrap_or(30)
        .min(area.width.saturating_sub(4) as usize) as u16;
    let body_h = if body.is_empty() {
        0
    } else {
        body.len() as u16 + 1
    };
    let h = (body_h + items.len() as u16 + 2).min(area.height);
    let rect = centered(area, inner_w + 2, h);
    Clear.render(rect, buf);
    let block = frame(title, theme);
    let inner = block.inner(rect);
    block.render(rect, buf);
    let mut y = inner.y;
    for line in body {
        if y >= inner.bottom() {
            return;
        }
        buf.set_string(
            inner.x + 1,
            y,
            truncate(line, inner.width.saturating_sub(2) as usize),
            Style::new(),
        );
        y += 1;
    }
    if !body.is_empty() {
        y += 1;
    }
    for (i, item) in items.iter().enumerate() {
        if y >= inner.bottom() {
            return;
        }
        let selected = i == cursor;
        let style = if selected {
            Style::new()
                .bg(theme.selection())
                .add_modifier(Modifier::BOLD)
        } else {
            Style::new()
        };
        buf.set_style(Rect::new(inner.x, y, inner.width, 1), style);
        let mark = if selected { "› " } else { "  " };
        let text = truncate(item, inner.width.saturating_sub(3) as usize);
        buf.set_string(inner.x, y, format!("{mark}{text}"), style);
        y += 1;
    }
}

/// Ввод строки с подсказкой и ошибкой.
pub fn render_input(
    buf: &mut Buffer,
    area: Rect,
    title: &str,
    prompt: &str,
    value: &str,
    error: Option<&str>,
    theme: &Theme,
) {
    let w = 56.min(area.width.saturating_sub(2));
    let rect = centered(area, w, 6);
    Clear.render(rect, buf);
    let block = frame(title, theme);
    let inner = block.inner(rect);
    block.render(rect, buf);
    let field_w = inner.width.saturating_sub(2) as usize;
    let shown = {
        let w = width(value);
        if w + 1 > field_w {
            let skip = w + 1 - field_w;
            value.chars().skip(skip).collect::<String>()
        } else {
            value.to_owned()
        }
    };
    let lines = vec![
        Line::styled(prompt.to_owned(), theme.dim()),
        Line::from(format!("{shown}▏")),
        match error {
            Some(e) => Line::styled(e.to_owned(), theme.error()),
            None => Line::styled("Enter — создать, Esc — отмена", theme.dim()),
        },
    ];
    Paragraph::new(lines).wrap(Wrap { trim: false }).render(
        Rect::new(
            inner.x + 1,
            inner.y,
            inner.width.saturating_sub(2),
            inner.height,
        ),
        buf,
    );
}
