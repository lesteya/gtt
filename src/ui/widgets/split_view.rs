//! Сплит-вью: старая версия слева, новая справа, строки выровнены, прокрутка синхронная.

use std::ops::Range;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use crate::diff::FileDiff;
use crate::diff::align::Kind;
use crate::ui::text::{truncate, width};
use crate::ui::theme::Theme;
use unicode_width::UnicodeWidthChar;

#[derive(Debug, Clone, Default)]
pub struct SplitState {
    pub cursor: usize,
    pub offset: usize,
    pub height: usize,
}

const MARGIN: usize = 3;

impl SplitState {
    pub fn move_by(&mut self, delta: isize, len: usize) {
        self.cursor = self
            .cursor
            .saturating_add_signed(delta)
            .min(len.saturating_sub(1));
        self.scroll_into_view(len);
    }

    pub fn page_by(&mut self, delta: isize, len: usize) {
        let h = self.height.max(1);
        self.offset = self
            .offset
            .saturating_add_signed(delta)
            .min(len.saturating_sub(h));
        self.move_by(delta, len);
    }

    pub fn half(&self) -> isize {
        (self.height / 2).max(1) as isize
    }

    /// Ставит курсор на строку и показывает её с отступом сверху.
    pub fn goto(&mut self, row: usize, len: usize) {
        self.cursor = row.min(len.saturating_sub(1));
        let h = self.height.max(1);
        if self.cursor < self.offset + MARGIN.min(h / 3)
            || self.cursor + MARGIN.min(h / 3) >= self.offset + h
        {
            self.offset = self.cursor.saturating_sub(MARGIN.min(h / 3));
        }
        self.scroll_into_view(len);
    }

    pub fn scroll_into_view(&mut self, len: usize) {
        let h = self.height.max(1);
        let m = MARGIN.min(h.saturating_sub(1) / 2);
        if self.cursor < self.offset + m {
            self.offset = self.cursor.saturating_sub(m);
        } else if self.cursor + m >= self.offset + h {
            self.offset = self.cursor + m + 1 - h;
        }
        self.offset = self.offset.min(len.saturating_sub(h));
    }
}

/// Спаны подсветки строки: диапазоны байтов и стиль.
pub type LineSpans = Vec<(Range<usize>, Style)>;

/// Выводит строку с подсветкой, разворачивая табуляцию и заменяя управляющие символы.
/// Возвращает x после текста.
fn draw_line(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    max: u16,
    line: &str,
    spans: Option<&LineSpans>,
    bg: Color,
) -> u16 {
    let mut col: u16 = 0;
    let mut span_i = 0;
    for (i, ch) in line.char_indices() {
        let style = spans
            .and_then(|s| {
                while span_i < s.len() && s[span_i].0.end <= i {
                    span_i += 1;
                }
                s.get(span_i)
                    .filter(|(r, _)| r.start <= i)
                    .map(|(_, st)| *st)
            })
            .unwrap_or_default()
            .bg(bg);
        let (text, w): (String, u16) = match ch {
            '\t' => {
                let n = 4 - col % 4;
                (" ".repeat(n as usize), n)
            }
            '\r' if i + 1 == line.len() => continue,
            c if (c as u32) < 0x20 => (char::from_u32(0x2400 + c as u32).unwrap().to_string(), 1),
            '\u{7f}' => ("␡".to_owned(), 1),
            c if c.is_control() => ("�".to_owned(), 1),
            c => (c.to_string(), c.width().unwrap_or(0) as u16),
        };
        if w == 0 {
            continue;
        }
        if col + w > max {
            break;
        }
        buf.set_string(x + col, y, &text, style);
        col += w;
    }
    x + col
}

fn hatch(buf: &mut Buffer, x: u16, y: u16, w: u16, theme: &Theme) {
    let s = "╱".repeat(w as usize);
    buf.set_string(x, y, s, theme.hatch());
}

fn digits(n: usize) -> u16 {
    (n.max(1).ilog10() + 1) as u16
}

pub struct Highlights<'a> {
    pub old: Option<&'a [LineSpans]>,
    pub new: Option<&'a [LineSpans]>,
}

pub fn render(
    buf: &mut Buffer,
    area: Rect,
    diff: &FileDiff,
    state: &mut SplitState,
    theme: &Theme,
    focused: bool,
    hl: Highlights,
) {
    if area.height < 2 || area.width < 10 {
        return;
    }
    let header = Rect::new(area.x, area.y, area.width, 1);
    let body = Rect::new(area.x, area.y + 1, area.width, area.height - 1);
    let half = area.width.saturating_sub(1) / 2;
    let left = Rect::new(body.x, body.y, half, body.height);
    let sep_x = body.x + half;
    let right = Rect::new(sep_x + 1, body.y, area.right() - sep_x - 1, body.height);

    use crate::git::blob::Source;
    let old_name = diff.req.old_path.as_deref().unwrap_or(&diff.req.path);
    let name = |src: &Source, n: &str| match src {
        Source::None => "файла нет".to_owned(),
        _ => n.to_owned(),
    };
    let lh = format!(" {} · {}", diff.old.label, name(&diff.old.source, old_name));
    let rh = format!(
        " {} · {}",
        diff.new.label,
        name(&diff.new.source, &diff.req.path)
    );
    buf.set_string(
        header.x,
        header.y,
        truncate(&lh, half as usize),
        theme.dim(),
    );
    buf.set_string(
        right.x,
        header.y,
        truncate(&rh, right.width as usize),
        theme.dim(),
    );

    if let Some(msg) = diff.placeholder() {
        let y = body.y + body.height / 2;
        let x = body.x + body.width.saturating_sub(width(&msg) as u16) / 2;
        buf.set_string(x, y, msg, theme.dim());
        return;
    }

    let rows = &diff.aligned.rows;
    state.height = body.height as usize;
    state.scroll_into_view(rows.len());
    let gutter = digits(diff.old.text.len().max(diff.new.text.len())) + 1;
    for y in body.y..body.bottom() {
        buf.set_string(sep_x, y, "│", theme.border());
    }
    if rows.is_empty() {
        let msg = "Файлы пусты";
        buf.set_string(body.x + 1, body.y, msg, theme.dim());
        return;
    }
    for (i, row) in rows
        .iter()
        .enumerate()
        .skip(state.offset)
        .take(body.height as usize)
    {
        let y = body.y + (i - state.offset) as u16;
        let cursor = i == state.cursor;
        let bg = theme.diff_bg(row.kind, cursor && focused);
        let sides = [
            (
                left,
                row.old,
                &diff.old.text,
                hl.old,
                matches!(row.kind, Kind::Insert),
            ),
            (
                right,
                row.new,
                &diff.new.text,
                hl.new,
                matches!(row.kind, Kind::Delete),
            ),
        ];
        for (pane, line, text, spans, empty) in sides {
            let num_style = if cursor && focused {
                theme
                    .line_number()
                    .add_modifier(Modifier::BOLD)
                    .fg(theme.tint(0.9))
            } else {
                theme.line_number()
            };
            let text_x = pane.x + gutter + 1;
            let text_w = pane.width.saturating_sub(gutter + 1);
            if empty {
                buf.set_style(
                    Rect::new(pane.x, y, gutter + 1, 1),
                    Style::new().bg(theme.diff_bg(Kind::Equal, cursor && focused)),
                );
                hatch(buf, text_x, y, text_w, theme);
                continue;
            }
            buf.set_style(Rect::new(pane.x, y, pane.width, 1), Style::new().bg(bg));
            let Some(l) = line else { continue };
            let num = format!("{:>w$} ", l + 1, w = gutter as usize);
            buf.set_string(pane.x, y, num, num_style.bg(bg));
            let li = l as usize;
            let end = draw_line(
                buf,
                text_x,
                y,
                text_w,
                text.line(li),
                spans.and_then(|s| s.get(li)),
                bg,
            );
            // Отличие только в переводе строки в конце файла.
            if row.kind == Kind::Modify && li + 1 == text.len() && !text.final_eol {
                let mark = " ∅ нет \\n в конце";
                let room = (pane.right()).saturating_sub(end) as usize;
                buf.set_string(end, y, truncate(mark, room), theme.dim().bg(bg));
            }
        }
    }
}
