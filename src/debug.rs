//! Служебные команды `gitea debug …` для проверки раскладки и картинок.

use anyhow::Result;

use crate::git::Git;
use crate::git::log::Log;
use crate::git::refs::{RefKind, Refs};
use crate::graph::palette::Palette;
use crate::graph::raster::{self, CellSize, Geometry};
use crate::graph::{self, text};

/// Метки ссылок коммита в стиле `git log --decorate`.
pub fn decorations(refs: &Refs, id: &str) -> String {
    let mut parts = Vec::new();
    let head_here = refs.head.as_deref() == Some(id);
    if head_here && refs.head_branch.is_none() {
        parts.push("HEAD".to_owned());
    }
    for r in refs.at(id) {
        parts.push(match r.kind {
            RefKind::Local if head_here && refs.is_current(r) => format!("HEAD -> {}", r.short),
            RefKind::Tag => format!("tag: {}", r.short),
            _ => r.short.clone(),
        });
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" ({})", parts.join(", "))
    }
}

/// Символьный граф и темы коммитов, по строке на коммит.
pub fn layout_text(git: &Git, max: Option<usize>) -> Result<String> {
    let refs = Refs::load(git)?;
    let log = Log::load(git, &refs)?;
    let layout = graph::build(&log, &refs);
    let n = max.map_or(log.len(), |m| m.min(log.len()));
    let graphs: Vec<String> = (0..n).map(|r| text::row_string(&layout, r)).collect();
    let width = graphs.iter().map(|g| g.chars().count()).max().unwrap_or(0);
    let mut out = String::new();
    for (r, g) in graphs.iter().enumerate() {
        let c = &log.commits[r];
        let pad = width - g.chars().count();
        let line = format!("{g}{:pad$}  {}{}", "", c.subject, decorations(&refs, &c.id));
        out.push_str(line.trim_end());
        out.push('\n');
    }
    Ok(out)
}

/// PNG со строками графа `start..start+rows`, сложенными друг под другом.
pub fn graph_png(
    git: &Git,
    start: usize,
    rows: usize,
    cell: CellSize,
    zoom: u32,
    out: &std::path::Path,
) -> Result<()> {
    let refs = Refs::load(git)?;
    let log = Log::load(git, &refs)?;
    let layout = graph::build(&log, &refs);
    let geo = Geometry::new(cell);
    let bg = [0x28, 0x2c, 0x34];
    let pm = raster::render_stack(&layout, start, rows, &geo, &Palette::for_background(bg), bg);
    std::fs::write(out, zoomed(&pm, zoom.max(1)).encode_png()?)?;
    Ok(())
}

/// Разбор `WxH`.
pub fn parse_cell(s: &str) -> Result<CellSize, String> {
    let (w, h) = s.split_once('x').ok_or("ожидается WxH, например 16x34")?;
    let w: u32 = w.parse().map_err(|_| "ширина клетки — целое число")?;
    let h: u32 = h.parse().map_err(|_| "высота клетки — целое число")?;
    if w == 0 || h == 0 {
        return Err("размер клетки должен быть больше нуля".into());
    }
    Ok(CellSize { w, h })
}

/// Увеличение без сглаживания: каждый пиксель становится квадратом `k×k`.
fn zoomed(pm: &tiny_skia::Pixmap, k: u32) -> tiny_skia::Pixmap {
    let (w, h) = (pm.width(), pm.height());
    let mut out = tiny_skia::Pixmap::new(w * k, h * k).expect("ненулевой размер");
    let src = pm.data();
    let dst = out.data_mut();
    for y in 0..h * k {
        for x in 0..w * k {
            let s = (((y / k) * w + x / k) * 4) as usize;
            let d = ((y * w * k + x) * 4) as usize;
            dst[d..d + 4].copy_from_slice(&src[s..s + 4]);
        }
    }
    out
}
