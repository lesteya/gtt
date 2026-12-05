//! Сессия TUI: init/restore, проба терминала, приостановка для внешних программ,
//! кадры в synchronized update с передачей картинок перед диффом ratatui.

use std::io::{Write, stdout};
use std::time::Duration;

use anyhow::Result;
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    BeginSynchronizedUpdate, EndSynchronizedUpdate, EnterAlternateScreen, enable_raw_mode,
};
use ratatui::{DefaultTerminal, Frame};

use super::kitty::ImageCache;
use super::probe::{self, GraphMode, Probe};
use crate::dlog;
use crate::graph::palette::Palette;
use crate::graph::raster::CellSize;

/// Чем рисуется граф.
pub enum Gfx {
    Text(Palette),
    Kitty(ImageCache),
}

impl Gfx {
    pub fn is_kitty(&self) -> bool {
        matches!(self, Gfx::Kitty(_))
    }
}

pub struct Session {
    terminal: DefaultTerminal,
    pub gfx: Gfx,
    pub probe: Probe,
}

const PROBE_TIMEOUT: Duration = Duration::from_millis(200);
const CACHE_SIZE: usize = 2000;
const FALLBACK_CELL: CellSize = CellSize { w: 8, h: 16 };

impl Session {
    pub fn start(mode: GraphMode) -> Result<Session> {
        let terminal = ratatui::try_init()?;
        let probe = match probe::open_tty() {
            Ok(mut tty) => {
                let mut p = probe::run(&mut tty, probe::QUERY, PROBE_TIMEOUT).unwrap_or_default();
                if p.cell.is_none() {
                    p.cell = probe::cell_from_winsize(&tty);
                }
                p
            }
            Err(_) => Probe::default(),
        };
        dlog!("проба: {probe:?}");
        let env = |k: &str| std::env::var(k).ok();
        let palette = Palette::for_background(probe.bg.unwrap_or(crate::ui::theme::DEFAULT_BG));
        let gfx = if probe::use_kitty(mode, &probe, env) {
            let cell = probe.cell.unwrap_or(FALLBACK_CELL);
            Gfx::Kitty(ImageCache::new(
                cell,
                palette,
                CACHE_SIZE,
                ImageCache::random_first_id(),
            ))
        } else {
            Gfx::Text(palette)
        };
        dlog!(
            "режим графа: {}",
            if gfx.is_kitty() { "kitty" } else { "text" }
        );
        Ok(Session {
            terminal,
            gfx,
            probe,
        })
    }

    /// Кадр: рендер, затем передача новых картинок, затем дифф ratatui;
    /// всё внутри synchronized update.
    pub fn draw(&mut self, render: impl FnOnce(&mut Frame, &mut Gfx)) -> Result<()> {
        let gfx = &mut self.gfx;
        execute!(stdout(), BeginSynchronizedUpdate)?;
        let res = self.terminal.draw(|frame| {
            render(frame, gfx);
            if let Gfx::Kitty(cache) = gfx {
                let bytes = cache.take_pending();
                if !bytes.is_empty() {
                    let _ = stdout().write_all(&bytes);
                }
            }
        });
        execute!(stdout(), EndSynchronizedUpdate)?;
        res?;
        Ok(())
    }

    /// Приостанавливает TUI, запускает `f` с обычным терминалом и возвращается.
    pub fn suspend<R>(&mut self, f: impl FnOnce() -> R) -> Result<R> {
        self.drop_images()?;
        ratatui::try_restore()?;
        let r = f();
        enable_raw_mode()?;
        execute!(stdout(), EnterAlternateScreen)?;
        self.full_redraw()?;
        Ok(r)
    }

    /// Следующий кадр перерисуется целиком. В отличие от `Terminal::clear`,
    /// не запрашивает позицию курсора у терминала.
    pub fn full_redraw(&mut self) -> Result<()> {
        let area = self.terminal.size()?.into();
        self.terminal.resize(area)?;
        Ok(())
    }

    /// Новый размер клетки (после смены шрифта): сброс кэша картинок.
    pub fn recheck_cell(&mut self) -> Result<()> {
        let Gfx::Kitty(cache) = &mut self.gfx else {
            return Ok(());
        };
        let Ok(mut tty) = probe::open_tty() else {
            return Ok(());
        };
        let approx = probe::cell_from_winsize(&tty);
        let cur = cache.cell();
        let changed = approx.is_some_and(|c| c.w.abs_diff(cur.w) > 1 || c.h.abs_diff(cur.h) > 1);
        if !changed {
            return Ok(());
        }
        let p = probe::run(&mut tty, probe::CELL_QUERY, PROBE_TIMEOUT).unwrap_or_default();
        let cell = p.cell.or(approx).unwrap_or(cur);
        dlog!("размер клетки: {cur:?} -> {cell:?}");
        if cell != cur {
            let palette = cache.palette.clone();
            cache.reset(cell, palette);
            self.full_redraw()?;
        }
        Ok(())
    }

    fn drop_images(&mut self) -> Result<()> {
        if let Gfx::Kitty(cache) = &mut self.gfx {
            cache.clear();
            let bytes = cache.take_pending();
            let mut out = stdout();
            out.write_all(&bytes)?;
            out.flush()?;
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        let r = self.drop_images();
        ratatui::try_restore()?;
        r
    }
}
