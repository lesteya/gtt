//! Проба терминала: цвет фона (OSC 11), поддержка Kitty graphics, размер клетки
//! в пикселях (`CSI 16 t`). Ответы читаются напрямую из tty до ответа DA1.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use crate::graph::raster::CellSize;

/// Запросы одной пачкой; DA1 в конце служит сторожем: терминалы отвечают по порядку.
pub const QUERY: &[u8] = b"\x1b]11;?\x1b\\\
\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\
\x1b_Ga=q,i=32,e=T,U=1\x1b\\\
\x1b[16t\
\x1b[c";

/// Только размер клетки — для повторной пробы после resize.
pub const CELL_QUERY: &[u8] = b"\x1b[16t\x1b[c";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Probe {
    pub bg: Option<[u8; 3]>,
    /// Ответ `OK` на запрос `a=q`.
    pub kitty: bool,
    /// Ответ на feature-запрос содержит `U=1`.
    pub placeholders: bool,
    pub cell: Option<CellSize>,
    /// Пришёл ответ DA1.
    pub done: bool,
}

/// Инкрементальный разбор ответов: последовательность может прийти по частям.
#[derive(Debug, Default)]
pub struct Parser {
    buf: Vec<u8>,
    pub probe: Probe,
}

impl Parser {
    pub fn feed(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
        let mut i = 0;
        while i < self.buf.len() {
            if self.buf[i] != 0x1b {
                i += 1;
                continue;
            }
            match self.sequence(i) {
                Some(end) => i = end,
                None => break,
            }
        }
        self.buf.drain(..i);
    }

    /// Разбирает последовательность с `start`; возвращает позицию за ней
    /// или `None`, если она ещё не пришла целиком.
    fn sequence(&mut self, start: usize) -> Option<usize> {
        let buf = &self.buf;
        let kind = *buf.get(start + 1)?;
        match kind {
            b']' | b'_' => {
                let body_start = start + 2;
                let mut j = body_start;
                let (body_end, end) = loop {
                    match buf.get(j)? {
                        0x07 if kind == b']' => break (j, j + 1),
                        0x1b => {
                            if *buf.get(j + 1)? == b'\\' {
                                break (j, j + 2);
                            }
                            // Обрыв: новая последовательность внутри — бросаем текущую.
                            return Some(j);
                        }
                        _ => j += 1,
                    }
                };
                let body = String::from_utf8_lossy(&buf[body_start..body_end]).into_owned();
                if kind == b']' {
                    self.osc(&body);
                } else {
                    self.apc(&body);
                }
                Some(end)
            }
            b'[' => {
                let mut j = start + 2;
                loop {
                    let b = *buf.get(j)?;
                    if (0x40..=0x7e).contains(&b) {
                        break;
                    }
                    j += 1;
                }
                let params = String::from_utf8_lossy(&buf[start + 2..j]).into_owned();
                let fin = buf[j];
                self.csi(&params, fin);
                Some(j + 1)
            }
            _ => Some(start + 1),
        }
    }

    fn osc(&mut self, body: &str) {
        if let Some(spec) = body.strip_prefix("11;") {
            self.probe.bg = parse_rgb(spec);
        }
    }

    fn apc(&mut self, body: &str) {
        let Some(body) = body.strip_prefix('G') else {
            return;
        };
        let (keys, msg) = body.split_once(';').unwrap_or((body, ""));
        let keys: Vec<(&str, &str)> = keys
            .split(',')
            .filter_map(|kv| kv.split_once('='))
            .collect();
        let has = |k: &str, v: &str| keys.iter().any(|&(a, b)| a == k && b == v);
        if has("i", "31") && msg == "OK" {
            self.probe.kitty = true;
        }
        if has("i", "32") && msg == "OK" && has("e", "T") && has("U", "1") {
            self.probe.placeholders = true;
        }
    }

    fn csi(&mut self, params: &str, fin: u8) {
        match fin {
            b't' => {
                let p: Vec<u32> = params.split(';').filter_map(|s| s.parse().ok()).collect();
                if let [6, h, w] = p[..]
                    && h > 0
                    && w > 0
                {
                    self.probe.cell = Some(CellSize { w, h });
                }
            }
            b'c' if params.starts_with('?') => self.probe.done = true,
            _ => {}
        }
    }
}

/// `rgb:RRRR/GGGG/BBBB` (1–4 шестнадцатеричные цифры на канал).
fn parse_rgb(spec: &str) -> Option<[u8; 3]> {
    let rest = spec
        .strip_prefix("rgb:")
        .or_else(|| spec.strip_prefix("rgba:"))?;
    let mut out = [0u8; 3];
    let mut parts = rest.split('/');
    for v in &mut out {
        let p = parts.next()?;
        if p.is_empty() || p.len() > 4 {
            return None;
        }
        let n = u32::from_str_radix(p, 16).ok()?;
        let max = (1u32 << (4 * p.len())) - 1;
        *v = ((n * 255 + max / 2) / max) as u8;
    }
    Some(out)
}

pub fn open_tty() -> std::io::Result<File> {
    OpenOptions::new().read(true).write(true).open("/dev/tty")
}

/// Отправляет запросы и читает ответы до DA1 или таймаута. Терминал должен быть
/// в raw-режиме, а читатель событий crossterm ещё (или сейчас) не читать tty.
pub fn run(tty: &mut File, query: &[u8], timeout: Duration) -> std::io::Result<Probe> {
    tty.write_all(query)?;
    tty.flush()?;
    let mut parser = Parser::default();
    let deadline = Instant::now() + timeout;
    let fd = tty.as_raw_fd();
    let mut buf = [0u8; 1024];
    while !parser.probe.done {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let ms = left.as_millis().clamp(1, i32::MAX as u128) as i32;
        let n = unsafe { libc::poll(&mut pfd, 1, ms) };
        if n < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if n == 0 {
            break;
        }
        let r = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if r <= 0 {
            break;
        }
        parser.feed(&buf[..r as usize]);
    }
    Ok(parser.probe)
}

/// Размер окна из `TIOCGWINSZ`: (колонки, строки, ширина и высота в пикселях).
pub fn winsize(tty: &File) -> Option<(u16, u16, u16, u16)> {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let r = unsafe { libc::ioctl(tty.as_raw_fd(), libc::TIOCGWINSZ, &mut ws) };
    (r == 0).then_some((ws.ws_col, ws.ws_row, ws.ws_xpixel, ws.ws_ypixel))
}

/// Приблизительный размер клетки из `TIOCGWINSZ` (остаток окна даёт ошибку до 1 px).
pub fn cell_from_winsize(tty: &File) -> Option<CellSize> {
    let (cols, rows, w, h) = winsize(tty)?;
    (cols > 0 && rows > 0 && w > 0 && h > 0).then(|| CellSize {
        w: (w / cols) as u32,
        h: (h / rows) as u32,
    })
}

/// Режим графа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphMode {
    #[default]
    Auto,
    Kitty,
    Text,
}

impl std::str::FromStr for GraphMode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "auto" => Ok(GraphMode::Auto),
            "kitty" => Ok(GraphMode::Kitty),
            "text" => Ok(GraphMode::Text),
            _ => Err(format!(
                "неизвестный режим графа {s:?}: auto, kitty или text"
            )),
        }
    }
}

/// Терминал по переменным окружения известен поддержкой Unicode-плейсхолдеров.
pub fn known_placeholder_terminal(env: impl Fn(&str) -> Option<String>) -> bool {
    let term = env("TERM").unwrap_or_default();
    let program = env("TERM_PROGRAM").unwrap_or_default().to_lowercase();
    term.contains("ghostty")
        || term.contains("kitty")
        || program == "ghostty"
        || program == "kitty"
        || env("KITTY_WINDOW_ID").is_some()
}

/// Включать ли Kitty-режим.
pub fn use_kitty(mode: GraphMode, probe: &Probe, env: impl Fn(&str) -> Option<String>) -> bool {
    match mode {
        GraphMode::Kitty => true,
        GraphMode::Text => false,
        GraphMode::Auto => {
            probe.kitty
                && probe.cell.is_some()
                && (probe.placeholders || known_placeholder_terminal(env))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GHOSTTY: &[u8] = b"\x1b]11;rgb:2828/2c2c/3434\x1b\\\
\x1b_Gi=31;OK\x1b\\\
\x1b_Gi=32;EINVAL: unknown key\x1b\\\
\x1b[6;34;16t\
\x1b[?62;22c";

    #[test]
    fn parses_full_reply() {
        let mut p = Parser::default();
        p.feed(GHOSTTY);
        assert_eq!(
            p.probe,
            Probe {
                bg: Some([0x28, 0x2c, 0x34]),
                kitty: true,
                placeholders: false,
                cell: Some(CellSize { w: 16, h: 34 }),
                done: true,
            }
        );
    }

    #[test]
    fn parses_reply_split_at_every_byte() {
        let mut p = Parser::default();
        for b in GHOSTTY {
            p.feed(std::slice::from_ref(b));
        }
        assert!(p.probe.done && p.probe.kitty);
        assert_eq!(p.probe.cell, Some(CellSize { w: 16, h: 34 }));
        assert_eq!(p.probe.bg, Some([0x28, 0x2c, 0x34]));
    }

    #[test]
    fn feature_reply_and_bel_terminator() {
        let mut p = Parser::default();
        p.feed(b"x\x1b]11;rgb:ff/ff/ff\x07\x1b_Gi=32,e=T,U=1;OK\x1b\\\x1b[?1;2c");
        assert_eq!(p.probe.bg, Some([255, 255, 255]));
        assert!(p.probe.placeholders);
        assert!(!p.probe.kitty);
        assert!(p.probe.done);
    }

    #[test]
    fn terminal_without_graphics() {
        let mut p = Parser::default();
        p.feed(b"\x1b[?65;1;9c");
        assert_eq!(
            p.probe,
            Probe {
                done: true,
                ..Probe::default()
            }
        );
    }

    #[test]
    fn broken_sequence_is_dropped() {
        let mut p = Parser::default();
        p.feed(b"\x1b]11;rgb:28\x1b[6;20;10t");
        p.feed(b"\x1b[?6c");
        assert_eq!(p.probe.bg, None);
        assert_eq!(p.probe.cell, Some(CellSize { w: 10, h: 20 }));
        assert!(p.probe.done);
    }

    #[test]
    fn rgb_scaling() {
        assert_eq!(parse_rgb("rgb:f/8/0"), Some([255, 136, 0]));
        assert_eq!(parse_rgb("rgb:ffff/0000/8080"), Some([255, 0, 128]));
        assert_eq!(parse_rgb("rgb:12/34"), None);
    }

    #[test]
    fn mode_selection() {
        let ok = Probe {
            kitty: true,
            cell: Some(CellSize { w: 8, h: 16 }),
            done: true,
            ..Probe::default()
        };
        let ghostty = |k: &str| (k == "TERM").then(|| "xterm-ghostty".to_owned());
        let tmux = |k: &str| match k {
            "TERM" => Some("tmux-256color".to_owned()),
            "TERM_PROGRAM" => Some("tmux".to_owned()),
            _ => None,
        };
        assert!(use_kitty(GraphMode::Auto, &ok, ghostty));
        assert!(!use_kitty(GraphMode::Auto, &ok, tmux));
        let feature = Probe {
            placeholders: true,
            ..ok.clone()
        };
        assert!(use_kitty(GraphMode::Auto, &feature, tmux));
        assert!(!use_kitty(GraphMode::Auto, &Probe::default(), ghostty));
        assert!(use_kitty(GraphMode::Kitty, &Probe::default(), tmux));
        assert!(!use_kitty(GraphMode::Text, &ok, ghostty));
    }
}
