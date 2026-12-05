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

/// Печатает строки графа с Kitty-плейсхолдерами прямо в терминал (без TUI).
pub fn graph_demo(git: &Git, rows: Option<usize>, keep: bool) -> Result<()> {
    use std::io::Write;
    use std::time::Duration;

    use crate::term::kitty::{self, ImageCache};
    use crate::term::probe;

    let mut tty = probe::open_tty()?;
    ratatui::crossterm::terminal::enable_raw_mode()?;
    let result = probe::run(&mut tty, probe::QUERY, Duration::from_millis(200));
    ratatui::crossterm::terminal::disable_raw_mode()?;
    let pr = result?;
    let env = |k: &str| std::env::var(k).ok();
    let winsize_cell = probe::cell_from_winsize(&tty);
    let cell = pr.cell.or(winsize_cell).unwrap_or(CellSize { w: 8, h: 16 });
    let bg = pr.bg.unwrap_or([0x28, 0x2c, 0x34]);
    let mut out = std::io::stdout().lock();
    writeln!(
        out,
        "TERM={} TERM_PROGRAM={} | kitty OK: {} | feature U=1: {} | DA1: {} | \
         клетка CSI 16t: {:?}, TIOCGWINSZ: {:?} | фон: {:?} | kitty-режим (auto): {}",
        env("TERM").unwrap_or_default(),
        env("TERM_PROGRAM").unwrap_or_default(),
        pr.kitty,
        pr.placeholders,
        pr.done,
        pr.cell,
        winsize_cell,
        pr.bg,
        probe::use_kitty(probe::GraphMode::Auto, &pr, env),
    )?;

    let refs = Refs::load(git)?;
    let log = Log::load(git, &refs)?;
    let layout = graph::build(&log, &refs);
    let term_rows = probe::winsize(&tty).map_or(24, |w| w.1 as usize);
    let n = rows
        .unwrap_or(term_rows.saturating_sub(4).max(1))
        .min(log.len());
    let mut cache = ImageCache::new(
        cell,
        Palette::for_background(bg),
        4096,
        ImageCache::random_first_id(),
    );
    for r in 0..n {
        let img = cache.get(&layout.row_key(r));
        out.write_all(&cache.take_pending())?;
        let ratatui::style::Color::Rgb(cr, cg, cb) = kitty::id_color(img.id) else {
            unreachable!()
        };
        // Третья строка — с фоном выделения: картинка должна быть прозрачной.
        let sel = r == 2;
        if sel {
            write!(out, "\x1b[48;2;62;68;81m")?;
        }
        write!(out, "\x1b[38;2;{cr};{cg};{cb}m")?;
        for col in 0..img.cols {
            out.write_all(kitty::placeholder(col).as_bytes())?;
        }
        let c = &log.commits[r];
        write!(
            out,
            "\x1b[39m {}{}{}\x1b[0m\r\n",
            c.subject,
            decorations(&refs, &c.id),
            if sel { "\x1b[K" } else { "" }
        )?;
    }
    out.flush()?;
    if !keep {
        write!(out, "Enter — выход (картинки будут удалены)")?;
        out.flush()?;
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        cache.clear();
        out.write_all(&cache.take_pending())?;
        out.flush()?;
    }
    Ok(())
}
