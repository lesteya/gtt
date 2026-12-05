//! Список коммитов: граф, метки ссылок, тема, автор, дата.
//! Текст начинается сразу за графом своей строки.

use std::num::NonZeroU16;

use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

use crate::git::refs::RefKind;
use crate::graph::text as graph_text;
use crate::history::LogData;
use crate::term::kitty;
use crate::term::session::Gfx;
use crate::ui::text::{sanitize, truncate, width};
use crate::ui::theme::Theme;

#[derive(Debug, Clone, Default)]
pub struct ListState {
    pub selected: usize,
    pub offset: usize,
    /// Высота окна списка с последнего рендера.
    pub height: usize,
}

impl ListState {
    pub fn select(&mut self, i: usize, len: usize) {
        self.selected = i.min(len.saturating_sub(1));
        self.scroll_into_view(len);
    }

    pub fn move_by(&mut self, delta: isize, len: usize) {
        let i = self.selected.saturating_add_signed(delta);
        self.select(i, len);
    }

    pub fn half_page(&self) -> usize {
        (self.height / 2).max(1)
    }

    /// Полстраницы вниз/вверх: сдвигаются и курсор, и окно.
    pub fn page_by(&mut self, delta: isize, len: usize) {
        let h = self.height.max(1);
        self.offset = self
            .offset
            .saturating_add_signed(delta)
            .min(len.saturating_sub(h));
        self.move_by(delta, len);
    }

    pub fn scroll_into_view(&mut self, len: usize) {
        let h = self.height.max(1);
        if self.selected < self.offset {
            self.offset = self.selected;
        } else if self.selected >= self.offset + h {
            self.offset = self.selected + 1 - h;
        }
        self.offset = self.offset.min(len.saturating_sub(h));
    }
}

const DATE_W: usize = 16;
const AUTHOR_W: usize = 16;

fn put(buf: &mut Buffer, x: u16, y: u16, right: u16, s: &str, style: Style) -> u16 {
    if x >= right {
        return x;
    }
    let (nx, _) = buf.set_stringn(x, y, s, (right - x) as usize, style);
    nx
}

pub fn render(
    buf: &mut Buffer,
    area: Rect,
    data: &LogData,
    list: &mut ListState,
    theme: &Theme,
    gfx: &mut Gfx,
    focused: bool,
) {
    list.height = area.height as usize;
    let len = data.log.len();
    list.scroll_into_view(len);
    let right = area.right();
    let show_date = area.width >= 50;
    let show_author = area.width >= 70;
    let tail = if show_date { DATE_W + 1 } else { 0 } + if show_author { AUTHOR_W + 1 } else { 0 };
    let max_graph = (area.width / 2).max(1);
    for (i, row) in (list.offset..len.min(list.offset + area.height as usize)).enumerate() {
        let y = area.y + i as u16;
        let selected = row == list.selected;
        let bg = if selected {
            if focused {
                theme.selection()
            } else {
                theme.selection_inactive()
            }
        } else {
            Color::Reset
        };
        let line = Rect::new(area.x, y, area.width, 1);
        buf.set_style(line, Style::new().bg(bg));

        let mut x = area.x;
        match gfx {
            Gfx::Kitty(cache) => {
                let img = cache.get(&data.layout.row_key(row));
                let cols = img.cols.min(max_graph);
                let fg = kitty::id_color(img.id);
                for c in 0..cols {
                    if let Some(cell) = buf.cell_mut((x + c, y)) {
                        cell.set_symbol(&kitty::placeholder(c));
                        cell.fg = fg;
                        cell.bg = bg;
                        cell.set_diff_option(CellDiffOption::ForcedWidth(NonZeroU16::MIN));
                    }
                }
                x += cols;
            }
            Gfx::Text(palette) => {
                let cells = graph_text::render_row(&data.layout, row);
                let cols = (cells.len() as u16).min(max_graph);
                for (c, tc) in cells.iter().take(cols as usize).enumerate() {
                    if let (Some(tc), Some(cell)) = (tc, buf.cell_mut((x + c as u16, y))) {
                        cell.set_char(tc.ch);
                        cell.fg = Color::Indexed(palette.ansi256(tc.color));
                    }
                }
                x += cols;
            }
        }
        x += 1;

        let commit = &data.log.commits[row];
        let text_right = right.saturating_sub(tail as u16).max(x);
        let head_here = data.refs.head.as_deref() == Some(commit.id.as_str());
        if head_here && data.refs.head_branch.is_none() {
            x = put(buf, x, y, text_right, " HEAD ", theme.chip_head());
            x = put(buf, x, y, text_right, " ", Style::new());
        }
        for r in data.refs.at(&commit.id) {
            let style = match r.kind {
                _ if head_here && data.refs.is_current(r) => theme.chip_head(),
                RefKind::Local => theme.chip_local(),
                RefKind::Remote => theme.chip_remote(),
                RefKind::Tag => theme.chip_tag(),
            };
            x = put(buf, x, y, text_right, &format!(" {} ", r.short), style);
            x = put(buf, x, y, text_right, " ", Style::new());
        }
        let subject = sanitize(&commit.subject);
        let room = text_right.saturating_sub(x) as usize;
        put(
            buf,
            x,
            y,
            text_right,
            &truncate(&subject, room),
            Style::new(),
        );

        let mut tx = text_right + 1;
        if show_author {
            let a = truncate(&sanitize(&commit.author), AUTHOR_W);
            put(buf, tx, y, right, &a, theme.dim());
            tx += AUTHOR_W as u16 + 1;
        }
        if show_date {
            let d = &commit.date;
            let pad = DATE_W.saturating_sub(width(d)) as u16;
            put(buf, tx + pad, y, right, d, theme.dim());
        }
    }
}
