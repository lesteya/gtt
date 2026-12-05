//! Дерево изменённых файлов: статус A/M/D/R, папки раскрываются, галочки в `gitea commit`.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

use crate::git::changes::FileChange;
use crate::tree::{Kind, Tree};
use crate::ui::text::{sanitize, truncate};
use crate::ui::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    On,
    Off,
    Partial,
}

impl Check {
    fn symbol(self) -> &'static str {
        match self {
            Check::On => "[x] ",
            Check::Off => "[ ] ",
            Check::Partial => "[-] ",
        }
    }
}

pub fn render(
    buf: &mut Buffer,
    area: Rect,
    tree: &mut Tree<FileChange>,
    theme: &Theme,
    focused: bool,
    check: Option<&dyn Fn(usize) -> Check>,
) {
    let h = area.height as usize;
    tree.scroll_into_view(h);
    let right = area.right();
    let visible: Vec<usize> = tree
        .visible()
        .iter()
        .skip(tree.offset)
        .take(h)
        .copied()
        .collect();
    for (row, &i) in visible.iter().enumerate() {
        let y = area.y + row as u16;
        let selected = tree.offset + row == tree.cursor;
        let bg = match (selected, focused) {
            (true, true) => theme.selection(),
            (true, false) => theme.selection_inactive(),
            _ => Color::Reset,
        };
        buf.set_style(Rect::new(area.x, y, area.width, 1), Style::new().bg(bg));
        let node = tree.node(i);
        let mut x = area.x + (node.depth as u16 * 2).min(area.width / 2);
        let mut put = |x: &mut u16, s: &str, style: Style| {
            if *x < right {
                let (nx, _) = buf.set_stringn(*x, y, s, (right - *x) as usize, style);
                *x = nx;
            }
        };
        if let Some(check) = check {
            let c = check(i);
            let style = if c == Check::Off {
                theme.dim()
            } else {
                theme.ok()
            };
            put(&mut x, c.symbol(), style);
        }
        match &node.kind {
            Kind::Dir { expanded } => {
                put(&mut x, if *expanded { "▾ " } else { "▸ " }, theme.dim());
                put(&mut x, &format!("{}/", sanitize(&node.name)), Style::new());
            }
            Kind::File(fc) => {
                put(
                    &mut x,
                    &format!("{} ", fc.status),
                    theme.status_letter(fc.status),
                );
                let name = sanitize(&node.name);
                let room = right.saturating_sub(x) as usize;
                put(&mut x, &truncate(&name, room), Style::new());
                if let Some(old) = &fc.old_path {
                    let parent = |p: &str| p.rsplit_once('/').map(|(d, _)| d.to_owned());
                    let shown = if parent(old) == parent(&fc.path) {
                        old.rsplit('/').next().unwrap_or(old).to_owned()
                    } else {
                        old.clone()
                    };
                    let room = right.saturating_sub(x) as usize;
                    put(
                        &mut x,
                        &truncate(&format!(" ← {}", sanitize(&shown)), room),
                        theme.dim(),
                    );
                }
            }
        }
    }
}
