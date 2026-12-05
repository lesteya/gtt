//! Загруженная история (лог, ссылки, раскладка) и детали коммита.

use anyhow::Result;

use crate::git::Git;
use crate::git::changes::{self, FileChange};
use crate::git::log::Log;
use crate::git::refs::{RefKind, Refs};
use crate::graph::{self, Layout};
use crate::tree::Tree;

pub struct LogData {
    pub refs: Refs,
    pub log: Log,
    pub layout: Layout,
    pub children: Vec<Vec<usize>>,
}

impl LogData {
    pub fn load(git: &Git) -> Result<LogData> {
        let refs = Refs::load(git)?;
        let log = Log::load(git, &refs)?;
        let layout = graph::build(&log, &refs);
        let children = log.children();
        Ok(LogData {
            refs,
            log,
            layout,
            children,
        })
    }

    pub fn head_row(&self) -> Option<usize> {
        self.refs.head.as_deref().and_then(|h| self.log.row_of(h))
    }

    /// Ветки (локальные и remote), в которых содержится коммит: текущая, локальные, remote.
    pub fn branches_containing(&self, row: usize) -> Vec<String> {
        let reach = self.log.descendants(&self.children, row);
        let mut out: Vec<(u8, &str)> = self
            .refs
            .list
            .iter()
            .filter(|r| r.kind != RefKind::Tag)
            .filter(|r| self.log.row_of(&r.target).is_some_and(|t| reach[t]))
            .map(|r| {
                let order = if self.refs.is_current(r) {
                    0
                } else if r.kind == RefKind::Local {
                    1
                } else {
                    2
                };
                (order, r.short.as_str())
            })
            .collect();
        out.sort();
        out.into_iter().map(|(_, s)| s.to_owned()).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Details {
    pub id: String,
    pub author: String,
    pub email: String,
    pub date: String,
    pub message: String,
    pub branches: Vec<String>,
}

impl Details {
    pub fn load(git: &Git, data: &LogData, row: usize) -> Result<Details> {
        let id = data.log.commits[row].id.clone();
        let out = git.run_text([
            "show",
            "-s",
            "--date=format-local:%Y-%m-%d %H:%M",
            "--format=%an%x00%ae%x00%ad%x00%B",
            &id,
            "--",
        ])?;
        let mut f = out.splitn(4, '\0');
        let mut next = || f.next().unwrap_or("").to_owned();
        let (author, email, date, message) = (next(), next(), next(), next());
        Ok(Details {
            id,
            author,
            email,
            date,
            message: message.trim_end().to_owned(),
            branches: data.branches_containing(row),
        })
    }
}

/// Всё, что показывается справа для выбранного коммита.
#[derive(Debug, Clone)]
pub struct CommitInfo {
    pub row: usize,
    pub details: Details,
    pub tree: Tree<FileChange>,
}

impl CommitInfo {
    pub fn load(git: &Git, data: &LogData, row: usize) -> Result<CommitInfo> {
        let details = Details::load(git, data, row)?;
        let commit = &data.log.commits[row];
        let files = changes::commit_changes(git, &commit.id, !commit.parents.is_empty())?;
        let tree = Tree::build(files.into_iter().map(|f| (f.path.clone(), f)));
        Ok(CommitInfo { row, details, tree })
    }
}
