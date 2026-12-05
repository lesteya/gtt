//! Служебные команды `gitea debug …` для проверки раскладки и картинок.

use anyhow::Result;

use crate::git::Git;
use crate::git::log::Log;
use crate::git::refs::{RefKind, Refs};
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
