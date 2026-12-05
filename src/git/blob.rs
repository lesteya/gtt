//! Содержимое версий файла: blob из git или файл рабочей копии.

use std::path::PathBuf;

use anyhow::{Context, Result};

use super::Git;

/// Файлы больше этого размера не показываются.
pub const MAX_SIZE: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    /// Файла нет на этой стороне.
    None,
    Blob(String),
    /// Путь относительно корня рабочей копии.
    Worktree(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Missing,
    Text(String),
    Binary,
    TooLarge(u64),
}

/// Как git: NUL в первых 8000 байтах — бинарный файл.
pub fn is_binary(data: &[u8]) -> bool {
    data.iter().take(8000).any(|&b| b == 0)
}

fn decode(data: Vec<u8>) -> Content {
    if is_binary(&data) {
        return Content::Binary;
    }
    Content::Text(match String::from_utf8(data) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    })
}

pub fn read(git: &Git, src: &Source) -> Result<Content> {
    match src {
        Source::None => Ok(Content::Missing),
        Source::Blob(id) => {
            let size: u64 = git
                .run_text(["cat-file", "-s", id])?
                .trim()
                .parse()
                .context("cat-file -s: не число")?;
            if size > MAX_SIZE {
                return Ok(Content::TooLarge(size));
            }
            Ok(decode(git.run(["cat-file", "blob", id])?))
        }
        Source::Worktree(rel) => {
            let path: PathBuf = git.root().join(rel);
            let meta = match std::fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Content::Missing),
                Err(e) => return Err(e).with_context(|| format!("не удалось прочитать {rel}")),
            };
            if meta.file_type().is_symlink() {
                let target = std::fs::read_link(&path)?;
                return Ok(Content::Text(target.to_string_lossy().into_owned()));
            }
            if meta.is_dir() {
                return Ok(Content::Missing);
            }
            if meta.len() > MAX_SIZE {
                return Ok(Content::TooLarge(meta.len()));
            }
            let data =
                std::fs::read(&path).with_context(|| format!("не удалось прочитать {rel}"))?;
            Ok(decode(data))
        }
    }
}
