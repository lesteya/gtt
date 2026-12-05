//! Пиксельный рендер строки графа (tiny-skia): прямые и диагонали между центрами
//! узлов соседних строк, круглые узлы, прозрачный фон.
//!
//! Строка рисует нижнюю половину рёбер к следующей строке и верхнюю — от предыдущей.
//! Каждое ребро рисуется целиком, а картинка обрезает лишнее, поэтому на стыке
//! соседних картинок линии совпадают.

use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform,
};

use super::layout::{Layout, RowKey, Seg};
use super::palette::Palette;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CellSize {
    pub w: u32,
    pub h: u32,
}

/// Геометрия графа в пикселях для заданного размера клетки.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub cell: CellSize,
    /// Шаг дорожек.
    pub lane: f32,
    pub radius: f32,
    pub line: f32,
    /// Отступ слева до первой дорожки.
    pub pad: f32,
}

impl Geometry {
    pub fn new(cell: CellSize) -> Geometry {
        let h = cell.h.max(4) as f32;
        let lane = (0.68 * h).max(4.0);
        Geometry {
            cell,
            lane,
            radius: (0.18 * h).max(1.5),
            line: (0.07 * h).max(1.0),
            pad: 0.15 * lane,
        }
    }

    /// Центр дорожки `pos` по горизонтали.
    pub fn x(&self, pos: u32) -> f32 {
        self.pad + self.lane * (pos as f32 + 0.5)
    }

    /// Ширина картинки строки в клетках.
    pub fn cells(&self, key: &RowKey) -> u16 {
        let half = self.line / 2.0;
        let mid = |s: &Seg| (self.x(s.from) + self.x(s.to)) / 2.0;
        let mut right = self.x(key.node.0) + self.radius;
        for s in &key.up {
            right = right.max(mid(s).max(self.x(s.to)) + half);
        }
        for s in &key.down {
            right = right.max(mid(s).max(self.x(s.from)) + half);
        }
        let px = right + 1.0;
        (px / self.cell.w.max(1) as f32).ceil().max(1.0) as u16
    }
}

fn paint(rgb: [u8; 3]) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(rgb[0], rgb[1], rgb[2], 255);
    p.anti_alias = true;
    p
}

/// Картинка строки: ровно `cells × cell.w` на `cell.h` пикселей.
pub fn render(key: &RowKey, geo: &Geometry, palette: &Palette) -> Pixmap {
    let cells = geo.cells(key) as u32;
    let (w, h) = (cells * geo.cell.w, geo.cell.h);
    let mut pm = Pixmap::new(w.max(1), h.max(1)).expect("ненулевой размер");
    let hf = h as f32;
    let cy = hf / 2.0;
    let node = key.node.0;
    let stroke = Stroke {
        width: geo.line,
        line_cap: LineCap::Butt,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };

    // Ломаные: (цвет, точки). Проходящее ребро — одна ломаная через центр строки.
    let mut lines: Vec<(u32, Vec<(f32, f32)>)> = Vec::new();
    for s in &key.up {
        let top = (geo.x(s.from), cy - hf);
        let center = (geo.x(s.to), cy);
        let pass = (s.to != node)
            .then(|| key.down.iter().find(|d| d.from == s.to))
            .flatten();
        match pass {
            Some(d) => lines.push((s.color, vec![top, center, (geo.x(d.to), cy + hf)])),
            None => lines.push((s.color, vec![top, center])),
        }
    }
    for s in key.down.iter().filter(|s| s.from == node) {
        lines.push((s.color, vec![(geo.x(node), cy), (geo.x(s.to), cy + hf)]));
    }
    // Ребро, начинающееся в строке без входа сверху (не бывает в корректной раскладке),
    // всё равно рисуем от центра.
    for s in key
        .down
        .iter()
        .filter(|s| s.from != node && !key.up.iter().any(|u| u.to == s.from))
    {
        lines.push((s.color, vec![(geo.x(s.from), cy), (geo.x(s.to), cy + hf)]));
    }
    // Старшие цепочки снизу, main поверх.
    lines.sort_by(|a, b| b.0.cmp(&a.0));
    for (color, pts) in &lines {
        let mut pb = PathBuilder::new();
        pb.move_to(pts[0].0, pts[0].1);
        for p in &pts[1..] {
            pb.line_to(p.0, p.1);
        }
        if let Some(path) = pb.finish() {
            pm.stroke_path(
                &path,
                &paint(palette.rgb(*color)),
                &stroke,
                Transform::identity(),
                None,
            );
        }
    }
    if let Some(circle) = PathBuilder::from_circle(geo.x(node), cy, geo.radius) {
        pm.fill_path(
            &circle,
            &paint(palette.rgb(key.node.1)),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    pm
}

/// Строки `start..start+rows` одной картинкой на фоне `bg` — для проверки стыков.
pub fn render_stack(
    layout: &Layout,
    start: usize,
    rows: usize,
    geo: &Geometry,
    palette: &Palette,
    bg: [u8; 3],
) -> Pixmap {
    let end = (start + rows).min(layout.rows.len());
    let images: Vec<Pixmap> = (start..end)
        .map(|r| render(&layout.row_key(r), geo, palette))
        .collect();
    let w = images.iter().map(Pixmap::width).max().unwrap_or(1);
    let h = geo.cell.h * images.len().max(1) as u32;
    let mut pm = Pixmap::new(w, h).expect("ненулевой размер");
    pm.fill(Color::from_rgba8(bg[0], bg[1], bg[2], 255));
    for (i, img) in images.iter().enumerate() {
        pm.draw_pixmap(
            0,
            (i as u32 * geo.cell.h) as i32,
            img.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    pm
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::layout;

    fn sample() -> Layout {
        // Ветвления, слияния и смещения дорожек.
        let parents: Vec<Vec<usize>> = vec![
            vec![2],
            vec![3],
            vec![4, 5, 6],
            vec![7],
            vec![7, 8],
            vec![9],
            vec![9],
            vec![9],
            vec![9],
            vec![],
        ];
        let ranks = [0u8, 3, 3, 3, 3, 3, 3, 3, 3, 3];
        layout::layout(parents.len(), |r| parents[r].as_slice(), |r| ranks[r])
    }

    fn alpha_row(pm: &Pixmap, y: u32) -> Vec<u8> {
        (0..pm.width())
            .map(|x| pm.pixel(x, y).unwrap().alpha())
            .collect()
    }

    #[test]
    fn image_size_is_whole_cells() {
        let l = sample();
        for cell in [
            CellSize { w: 8, h: 17 },
            CellSize { w: 16, h: 34 },
            CellSize { w: 9, h: 21 },
        ] {
            let geo = Geometry::new(cell);
            for r in 0..l.rows.len() {
                let key = l.row_key(r);
                let pm = render(&key, &geo, &Palette::dark());
                assert_eq!(pm.width(), geo.cells(&key) as u32 * cell.w);
                assert_eq!(pm.height(), cell.h);
                // Всё, что рисует строка, помещается в картинку: правый столбец пуст.
                let last = pm.width() - 1;
                for y in 0..cell.h {
                    assert!(pm.pixel(last, y).unwrap().alpha() < 32, "строка {r}, y={y}");
                }
            }
        }
    }

    #[test]
    fn lines_meet_at_row_boundaries() {
        let l = sample();
        let geo = Geometry::new(CellSize { w: 16, h: 34 });
        let pal = Palette::dark();
        let images: Vec<Pixmap> = (0..l.rows.len())
            .map(|r| render(&l.row_key(r), &geo, &pal))
            .collect();
        for r in 0..l.rows.len() - 1 {
            if l.rows[r].down.is_empty() {
                continue;
            }
            let a = alpha_row(&images[r], geo.cell.h - 1);
            let b = alpha_row(&images[r + 1], 0);
            let sa: u32 = a.iter().map(|&v| v as u32).sum();
            let sb: u32 = b.iter().map(|&v| v as u32).sum();
            let diff = sa.abs_diff(sb) as f32 / sa.max(sb) as f32;
            assert!(diff < 0.2, "строка {r}: покрытие {sa} против {sb}");
            // Каждый закрашенный пиксель снизу строки r продолжается сверху строки r+1.
            for (x, &v) in a.iter().enumerate() {
                if v > 128 {
                    let lo = x.saturating_sub(3);
                    let hi = (x + 3).min(b.len() - 1);
                    assert!(
                        (lo..=hi).any(|i| b.get(i).copied().unwrap_or(0) > 0),
                        "строка {r}: разрыв в x={x}"
                    );
                }
            }
        }
    }

    #[test]
    fn node_center_has_node_color() {
        let l = sample();
        let geo = Geometry::new(CellSize { w: 16, h: 34 });
        let pal = Palette::dark();
        for r in 0..l.rows.len() {
            let key = l.row_key(r);
            let pm = render(&key, &geo, &pal);
            let px = pm.pixel(geo.x(key.node.0) as u32, geo.cell.h / 2).unwrap();
            let [cr, cg, cb] = pal.rgb(key.node.1);
            assert_eq!(
                (px.red(), px.green(), px.blue(), px.alpha()),
                (cr, cg, cb, 255),
                "строка {r}"
            );
            // Углы картинки прозрачны.
            assert_eq!(pm.pixel(pm.width() - 1, 0).unwrap().alpha(), 0);
        }
    }
}
