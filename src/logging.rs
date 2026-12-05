//! Отладочный лог в файл из переменной `GITEA_LOG`.

use std::fs::File;
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static LOG: OnceLock<Option<(Mutex<File>, Instant)>> = OnceLock::new();

fn sink() -> &'static Option<(Mutex<File>, Instant)> {
    LOG.get_or_init(|| {
        let path = std::env::var_os("GITEA_LOG")?;
        let file = File::options().create(true).append(true).open(path).ok()?;
        Some((Mutex::new(file), Instant::now()))
    })
}

pub fn enabled() -> bool {
    sink().is_some()
}

pub fn write(args: std::fmt::Arguments) {
    if let Some((file, start)) = sink()
        && let Ok(mut f) = file.lock()
    {
        let _ = writeln!(f, "[{:>9.3}] {args}", start.elapsed().as_secs_f64());
    }
}

/// `dlog!("...", args)` — запись в отладочный лог, если задан `GITEA_LOG`.
#[macro_export]
macro_rules! dlog {
    ($($arg:tt)*) => {
        if $crate::logging::enabled() {
            $crate::logging::write(format_args!($($arg)*));
        }
    };
}
