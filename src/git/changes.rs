//! Изменённые файлы: коммит против первого родителя (`diff-tree --raw -z`).

use anyhow::Result;

use super::Git;

/// Нулевой id в выводе git: файла нет на этой стороне.
pub const ZERO_ID: &str = "0000000000000000000000000000000000000000";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// `A`, `M`, `D`, `R`, `C`, `T`, `U`, `?`.
    pub status: char,
    pub path: String,
    /// Исходный путь для переименований и копий.
    pub old_path: Option<String>,
    /// Blob в родителе (`None` — файла не было).
    pub old_id: Option<String>,
    /// Blob в коммите (`None` — файл удалён). Для рабочей копии — `None` и `worktree`.
    pub new_id: Option<String>,
    pub old_mode: u32,
    pub new_mode: u32,
}

impl FileChange {
    /// Подмодуль (gitlink) на любой стороне.
    pub fn is_submodule(&self) -> bool {
        self.old_mode == 0o160000 || self.new_mode == 0o160000
    }
}

fn id(s: &str) -> Option<String> {
    (!s.is_empty() && s.bytes().any(|b| b != b'0')).then(|| s.to_owned())
}

/// Файлы коммита относительно первого родителя; `has_parent == false` — корневой коммит.
pub fn commit_changes(git: &Git, commit: &str, has_parent: bool) -> Result<Vec<FileChange>> {
    let mut args = vec![
        "diff-tree",
        "-r",
        "-M",
        "--raw",
        "-z",
        "--no-abbrev",
        "--no-commit-id",
    ];
    let parent = format!("{commit}^1");
    if has_parent {
        args.extend([parent.as_str(), commit]);
    } else {
        args.extend(["--root", commit]);
    }
    args.push("--");
    Ok(parse_raw(&git.run(&args)?))
}

/// Разбор `--raw -z`: `:<old mode> <new mode> <old id> <new id> <status>\0<path>\0[<path>\0]`.
pub fn parse_raw(data: &[u8]) -> Vec<FileChange> {
    let text = String::from_utf8_lossy(data);
    let mut fields = text.split('\0');
    let mut out = Vec::new();
    while let Some(meta) = fields.next() {
        let Some(meta) = meta.strip_prefix(':') else {
            continue;
        };
        let m: Vec<&str> = meta.split(' ').collect();
        let [old_mode, new_mode, old_id, new_id, status] = m[..] else {
            continue;
        };
        let st = status.chars().next().unwrap_or('M');
        let Some(first) = fields.next() else { break };
        let (path, old_path) = if matches!(st, 'R' | 'C') {
            let Some(second) = fields.next() else { break };
            (second.to_owned(), Some(first.to_owned()))
        } else {
            (first.to_owned(), None)
        };
        out.push(FileChange {
            status: st,
            path,
            old_path,
            old_id: id(old_id),
            new_id: id(new_id),
            old_mode: u32::from_str_radix(old_mode, 8).unwrap_or(0),
            new_mode: u32::from_str_radix(new_mode, 8).unwrap_or(0),
        });
    }
    out
}
