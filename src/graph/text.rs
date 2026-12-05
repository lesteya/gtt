//! Символьный рендер строки графа: две клетки на дорожку, `●`, `│`, скруглённые углы, `─`.
//!
//! Смещение ребра между строками рисуется горизонталью в строке узла-источника,
//! если ребро выходит из узла, иначе — в строке, куда ребро приходит.

use super::layout::Layout;

const U: u8 = 1;
const D: u8 = 2;
const L: u8 = 4;
const R: u8 = 8;

/// Клетка символьного графа: символ и ключ цвета.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextCell {
    pub ch: char,
    pub color: u32,
}

#[derive(Clone, Copy, Default)]
struct Acc {
    bits: u8,
    color: Option<u32>,
    node: bool,
}

struct Row {
    cells: Vec<Acc>,
}

impl Row {
    fn at(&mut self, col: usize) -> &mut Acc {
        if col >= self.cells.len() {
            self.cells.resize(col + 1, Acc::default());
        }
        &mut self.cells[col]
    }

    /// Вертикальная связь: цвет вертикали важнее цвета горизонтали.
    fn vert(&mut self, lane: u32, bits: u8, color: u32) {
        let c = self.at(2 * lane as usize);
        c.bits |= bits;
        c.color = Some(color);
    }

    fn add(&mut self, col: usize, bits: u8, color: u32) {
        let c = self.at(col);
        c.bits |= bits;
        c.color.get_or_insert(color);
    }

    /// Горизонталь между дорожками `a` и `b`; концы получают связь в сторону друг друга.
    fn horiz(&mut self, a: u32, b: u32, color: u32) {
        let (lo, hi) = (a.min(b) as usize, a.max(b) as usize);
        self.add(2 * lo, R, color);
        self.add(2 * hi, L, color);
        for col in 2 * lo + 1..2 * hi {
            self.add(col, L | R, color);
        }
    }
}

fn glyph(bits: u8) -> char {
    match bits {
        0 => ' ',
        b if b == U | D || b == U || b == D => '│',
        b if b == L | R || b == L || b == R => '─',
        b if b == D | R => '╭',
        b if b == D | L => '╮',
        b if b == U | R => '╰',
        b if b == U | L => '╯',
        b if b == U | D | R => '├',
        b if b == U | D | L => '┤',
        b if b == D | L | R => '┬',
        b if b == U | L | R => '┴',
        _ => '┼',
    }
}

/// Клетки строки `r`; `None` — пустая клетка.
pub fn render_row(layout: &Layout, r: usize) -> Vec<Option<TextCell>> {
    let row = &layout.rows[r];
    let mut acc = Row { cells: Vec::new() };
    if r > 0 {
        let prev_node = layout.rows[r - 1].node_pos;
        for s in layout.up(r) {
            if s.from == s.to || s.from == prev_node {
                acc.vert(s.to, U, s.color);
            } else {
                acc.vert(s.from, U, s.color);
                acc.horiz(s.from, s.to, s.color);
            }
        }
    }
    for s in &row.down {
        if s.from == s.to {
            acc.vert(s.from, D, s.color);
        } else if s.from == row.node_pos {
            acc.horiz(s.from, s.to, s.color);
            acc.vert(s.to, D, s.color);
        } else {
            acc.vert(s.from, D, s.color);
        }
    }
    let node = acc.at(2 * row.node_pos as usize);
    node.node = true;
    node.color = Some(row.node_color);
    acc.cells
        .iter()
        .map(|c| {
            let color = c.color?;
            let ch = if c.node { '●' } else { glyph(c.bits) };
            Some(TextCell { ch, color })
        })
        .collect()
}

/// Строка графа как текст без цветов (для отладки и снимков).
pub fn row_string(layout: &Layout, r: usize) -> String {
    render_row(layout, r)
        .iter()
        .map(|c| c.map_or(' ', |c| c.ch))
        .collect()
}
