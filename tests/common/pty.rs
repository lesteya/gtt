//! Запуск gitea в псевдотерминале: portable-pty + vt100. Заглушка терминала отвечает
//! на DA1, `CSI 16 t`, OSC 11 и (по желанию) на kitty-запрос.

use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use portable_pty::{Child, CommandBuilder, ExitStatus, MasterPty, PtySize, native_pty_system};

use super::Repo;

pub struct Options {
    pub cols: u16,
    pub rows: u16,
    /// Отвечать `OK` на kitty-запрос `a=q`.
    pub kitty: bool,
    pub env: Vec<(String, String)>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            cols: 120,
            rows: 30,
            kitty: false,
            env: Vec::new(),
        }
    }
}

pub struct Term {
    /// Ответ на `CSI 16 t`: размер клетки (ширина, высота).
    pub cell: Arc<Mutex<(u32, u32)>>,
    parser: Arc<Mutex<vt100::Parser>>,
    raw: Arc<Mutex<Vec<u8>>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    child: Box<dyn Child + Send + Sync>,
    _master: Box<dyn MasterPty + Send>,
}

const QUERIES: &[(&[u8], &str)] = &[
    (b"\x1b]11;?\x1b\\", "osc11"),
    (b"\x1b_Gi=31,", "kitty"),
    (b"\x1b[16t", "cell"),
    (b"\x1b[c", "da1"),
];

fn reply(kind: &str, kitty: bool, cell: (u32, u32)) -> Vec<u8> {
    match kind {
        "osc11" => b"\x1b]11;rgb:2828/2c2c/3434\x1b\\".to_vec(),
        "kitty" if kitty => b"\x1b_Gi=31;OK\x1b\\".to_vec(),
        "cell" => format!("\x1b[6;{};{}t", cell.1, cell.0).into_bytes(),
        "da1" => b"\x1b[?62;22c".to_vec(),
        _ => Vec::new(),
    }
}

impl Term {
    pub fn spawn(repo: &Repo, args: &[&str], opts: Options) -> Term {
        let pty = native_pty_system();
        let pair = pty
            .openpty(PtySize {
                rows: opts.rows,
                cols: opts.cols,
                pixel_width: opts.cols * 8,
                pixel_height: opts.rows * 16,
            })
            .unwrap();
        let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_gitea"));
        cmd.args(args);
        cmd.cwd(repo.path());
        cmd.env_clear();
        cmd.env("PATH", std::env::var("PATH").unwrap());
        cmd.env("TERM", "xterm-256color");
        for (k, v) in repo.env() {
            cmd.env(k, v);
        }
        for (k, v) in &opts.env {
            cmd.env(k, v);
        }
        let child = pair.slave.spawn_command(cmd).unwrap();
        drop(pair.slave);
        let parser = Arc::new(Mutex::new(vt100::Parser::new(
            NonZeroU16::new(opts.rows).unwrap(),
            NonZeroU16::new(opts.cols).unwrap(),
            0,
        )));
        let raw = Arc::new(Mutex::new(Vec::new()));
        let writer: Arc<Mutex<Box<dyn Write + Send>>> =
            Arc::new(Mutex::new(pair.master.take_writer().unwrap()));
        let mut reader = pair.master.try_clone_reader().unwrap();
        let cell = Arc::new(Mutex::new((8u32, 16u32)));
        {
            let (parser, raw, writer) = (parser.clone(), raw.clone(), writer.clone());
            let cell = cell.clone();
            let kitty = opts.kitty;
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                let mut scanned = 0usize;
                loop {
                    let n = match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    parser.lock().unwrap().process(&buf[..n]);
                    let mut raw = raw.lock().unwrap();
                    raw.extend_from_slice(&buf[..n]);
                    // Запросы по порядку появления в потоке.
                    let from = scanned.saturating_sub(16);
                    let mut found: Vec<(usize, &str)> = Vec::new();
                    for (q, kind) in QUERIES {
                        let mut i = from;
                        while let Some(p) = find(&raw[i..], q) {
                            let at = i + p;
                            if at + q.len() > scanned {
                                found.push((at, kind));
                            }
                            i = at + q.len();
                        }
                    }
                    found.sort();
                    found.dedup();
                    scanned = raw.len();
                    drop(raw);
                    let mut w = writer.lock().unwrap();
                    for (_, kind) in found {
                        let _ = w.write_all(&reply(kind, kitty, *cell.lock().unwrap()));
                    }
                    let _ = w.flush();
                }
            });
        }
        Term {
            cell,
            parser,
            raw,
            writer,
            child,
            _master: pair.master,
        }
    }

    /// Меняет размер окна (как при смене шрифта: пиксели те же, клеток меньше).
    pub fn resize(&self, cols: u16, rows: u16, pixel_w: u16, pixel_h: u16) {
        self._master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: pixel_w,
                pixel_height: pixel_h,
            })
            .unwrap();
        self.parser.lock().unwrap().set_size(
            NonZeroU16::new(rows).unwrap(),
            NonZeroU16::new(cols).unwrap(),
        );
    }

    pub fn send(&self, keys: &str) {
        let mut w = self.writer.lock().unwrap();
        w.write_all(keys.as_bytes()).unwrap();
        w.flush().unwrap();
    }

    pub fn screen(&self) -> String {
        self.parser.lock().unwrap().screen().contents()
    }

    pub fn with_screen<R>(&self, f: impl FnOnce(&vt100::Screen) -> R) -> R {
        f(self.parser.lock().unwrap().screen())
    }

    pub fn raw(&self) -> Vec<u8> {
        self.raw.lock().unwrap().clone()
    }

    /// Ждёт, пока экран не начнёт удовлетворять условию; паникует по таймауту.
    pub fn wait_until(&self, what: &str, pred: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let s = self.screen();
            if pred(&s) {
                return s;
            }
            if Instant::now() > deadline {
                panic!("не дождались: {what}\nэкран:\n{s}");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn wait_for(&self, needle: &str) -> String {
        self.wait_until(needle, |s| s.contains(needle))
    }

    /// Строка экрана, содержащая `needle`, с атрибутами выделения.
    pub fn row_with(&self, needle: &str) -> Option<u16> {
        self.with_screen(|s| {
            let (rows, cols) = s.size();
            (0..rows.get()).find(|&r| {
                let line: String = (0..cols.get())
                    .filter_map(|c| s.cell(r, c).map(|c| c.contents().to_owned()))
                    .collect();
                line.contains(needle)
            })
        })
    }

    pub fn wait_exit(&mut self) -> ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(st) = self.child.try_wait().unwrap() {
                // Дочитываем вывод.
                std::thread::sleep(Duration::from_millis(50));
                return st;
            }
            if Instant::now() > deadline {
                let _ = self.child.kill();
                panic!("процесс не завершился\nэкран:\n{}", self.screen());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
        }
    }
}

pub fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}
