//! Панель информации о выбранном коммите.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget, Wrap};

use crate::history::Details;
use crate::ui::text::sanitize;
use crate::ui::theme::Theme;

pub fn render(buf: &mut Buffer, area: Rect, details: Option<&Details>, theme: &Theme) {
    let Some(d) = details else {
        return;
    };
    let mut lines: Vec<Line> = Vec::new();
    let mut msg = d.message.lines();
    let subject = msg.next().unwrap_or("");
    lines.push(Line::styled(
        sanitize(subject),
        Style::new().add_modifier(Modifier::BOLD),
    ));
    lines.push(Line::styled(d.id.clone(), theme.hash()));
    lines.push(Line::from(vec![
        Span::styled("Автор: ", theme.dim()),
        Span::raw(format!("{} <{}>", sanitize(&d.author), sanitize(&d.email))),
    ]));
    lines.push(Line::from(vec![
        Span::styled("Дата:  ", theme.dim()),
        Span::raw(d.date.clone()),
    ]));
    let branches = if d.branches.is_empty() {
        "—".to_owned()
    } else {
        d.branches.join(", ")
    };
    lines.push(Line::from(vec![
        Span::styled("Ветки: ", theme.dim()),
        Span::raw(branches),
    ]));
    let body: Vec<&str> = msg.skip_while(|l| l.trim().is_empty()).collect();
    if !body.is_empty() {
        lines.push(Line::raw(""));
        lines.extend(body.iter().map(|l| Line::raw(sanitize(l))));
    }
    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .render(area, buf);
}
