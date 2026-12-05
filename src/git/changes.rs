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

/// Изменения рабочей копии относительно HEAD (`git status --porcelain=v2 -z`).
/// `new_id` всегда `None`: новая версия читается с диска.
pub fn worktree_changes(git: &Git) -> Result<Vec<FileChange>> {
    let out = git.run(["status", "--porcelain=v2", "-z", "--untracked-files=all"])?;
    Ok(parse_status(&out))
}

fn mode(s: &str) -> u32 {
    u32::from_str_radix(s, 8).unwrap_or(0)
}

/// Разбор `--porcelain=v2 -z`: статус считается как HEAD против рабочей копии.
pub fn parse_status(data: &[u8]) -> Vec<FileChange> {
    let text = String::from_utf8_lossy(data);
    let mut fields = text.split('\0');
    let mut out = Vec::new();
    let entry = |status: char,
                 path: &str,
                 old_path: Option<String>,
                 m_head: &str,
                 h_head: &str,
                 m_wt: &str| {
        FileChange {
            status,
            path: path.to_owned(),
            old_path,
            old_id: id(h_head).filter(|_| mode(m_head) != 0),
            new_id: None,
            old_mode: mode(m_head),
            new_mode: mode(m_wt),
        }
    };
    while let Some(rec) = fields.next() {
        let Some((kind, rest)) = rec.split_once(' ') else {
            continue;
        };
        match kind {
            "1" => {
                // XY sub mH mI mW hH hI path
                let f: Vec<&str> = rest.splitn(8, ' ').collect();
                let [_, _, m_h, _, m_w, h_h, _, path] = f[..] else {
                    continue;
                };
                let status = match (mode(m_h) != 0, mode(m_w) != 0) {
                    (false, true) => 'A',
                    (true, false) => 'D',
                    (true, true) => 'M',
                    (false, false) => continue,
                };
                out.push(entry(status, path, None, m_h, h_h, m_w));
            }
            "2" => {
                // XY sub mH mI mW hH hI Xscore path \0 origPath
                let f: Vec<&str> = rest.splitn(9, ' ').collect();
                let [xy, _, m_h, _, m_w, h_h, _, score, path] = f[..] else {
                    continue;
                };
                let Some(orig) = fields.next() else { break };
                let copy = score.starts_with('C') || xy.starts_with('C');
                let status = if mode(m_w) == 0 {
                    'D'
                } else if copy {
                    'C'
                } else {
                    'R'
                };
                out.push(entry(status, path, Some(orig.to_owned()), m_h, h_h, m_w));
            }
            "u" => {
                // XY sub m1 m2 m3 mW h1 h2 h3 path; HEAD — сторона «ours» (2).
                let f: Vec<&str> = rest.splitn(10, ' ').collect();
                let [_, _, _, m2, _, m_w, _, h2, _, path] = f[..] else {
                    continue;
                };
                out.push(entry('U', path, None, m2, h2, m_w));
            }
            "?" => out.push(FileChange {
                status: '?',
                path: rest.to_owned(),
                old_path: None,
                old_id: None,
                new_id: None,
                old_mode: 0,
                new_mode: 0o100644,
            }),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_v2_records() {
        let h = "1111111111111111111111111111111111111111";
        let z = ZERO_ID;
        let data = format!(
            "1 .M N... 100644 100644 100644 {h} {h} mod.txt\0\
             1 A. N... 000000 100644 100644 {z} {h} new file.txt\0\
             1 .D N... 100644 100644 000000 {h} {h} gone.txt\0\
             1 AD N... 000000 100644 000000 {z} {h} ghost.txt\0\
             2 R. N... 100644 100644 100644 {h} {h} R100 dir/new.txt\0dir/old.txt\0\
             u UU N... 100644 100644 100644 100644 {h} {h} {h} conflict.txt\0\
             ? папка/неотслеживаемый.txt\0"
        );
        let st = parse_status(data.as_bytes());
        let s: Vec<String> = st
            .iter()
            .map(|c| {
                format!(
                    "{} {} {:?} {}",
                    c.status,
                    c.path,
                    c.old_path,
                    c.old_id.is_some()
                )
            })
            .collect();
        assert_eq!(
            s,
            [
                "M mod.txt None true",
                "A new file.txt None false",
                "D gone.txt None true",
                "R dir/new.txt Some(\"dir/old.txt\") true",
                "U conflict.txt None true",
                "? папка/неотслеживаемый.txt None false",
            ]
        );
    }
}
