//! Ссылки: ветки, remote-ветки, теги, HEAD.

use std::collections::HashMap;

use anyhow::Result;

use super::Git;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RefKind {
    Local,
    Remote,
    Tag,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ref {
    /// Полное имя: `refs/heads/main`.
    pub name: String,
    /// Короткое имя для показа: `main`, `origin/main`, `v1.0`.
    pub short: String,
    pub kind: RefKind,
    /// Для remote-веток — имя remote (`origin`).
    pub remote: Option<String>,
    /// Имя ветки без remote: `main` для `origin/main`; для остальных совпадает с `short`.
    pub branch: String,
    /// Коммит, на который указывает ссылка (для аннотированных тегов — разыменованный).
    pub target: String,
    /// Полное имя upstream для локальной ветки.
    pub upstream: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Refs {
    pub list: Vec<Ref>,
    /// Коммит HEAD; `None` в пустом репозитории.
    pub head: Option<String>,
    /// Текущая ветка (короткое имя); `None` при detached HEAD.
    pub head_branch: Option<String>,
    by_target: HashMap<String, Vec<usize>>,
}

const FORMAT: &str =
    "--format=%(refname)%00%(objectname)%00%(*objectname)%00%(upstream)%00%(symref)";

impl Refs {
    pub fn load(git: &Git) -> Result<Refs> {
        let remotes_text = git.run_text(["remote"])?;
        let remotes: Vec<&str> = remotes_text.lines().filter(|l| !l.is_empty()).collect();
        let refs_text = git.run_text([
            "for-each-ref",
            FORMAT,
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ])?;
        let head = git
            .output(["rev-parse", "-q", "--verify", "HEAD^{commit}"])?
            .status
            .success()
            .then(|| git.run_text(["rev-parse", "HEAD"]))
            .transpose()?
            .map(|s| s.trim().to_owned());
        let sym = git.output(["symbolic-ref", "-q", "HEAD"])?;
        let head_branch = sym
            .status
            .success()
            .then(|| String::from_utf8_lossy(&sym.stdout).trim().to_owned())
            .and_then(|s| s.strip_prefix("refs/heads/").map(str::to_owned));
        Ok(Refs::parse(&refs_text, &remotes, head, head_branch))
    }

    pub fn parse(
        text: &str,
        remotes: &[&str],
        head: Option<String>,
        head_branch: Option<String>,
    ) -> Refs {
        let mut list = Vec::new();
        for line in text.lines() {
            let f: Vec<&str> = line.split('\0').collect();
            let [name, object, peeled, upstream, symref] = f[..] else {
                continue;
            };
            if !symref.is_empty() {
                continue;
            }
            let target = if peeled.is_empty() { object } else { peeled }.to_owned();
            let upstream = (!upstream.is_empty()).then(|| upstream.to_owned());
            let r = if let Some(short) = name.strip_prefix("refs/heads/") {
                Ref {
                    name: name.to_owned(),
                    short: short.to_owned(),
                    kind: RefKind::Local,
                    remote: None,
                    branch: short.to_owned(),
                    target,
                    upstream,
                }
            } else if let Some(short) = name.strip_prefix("refs/remotes/") {
                let remote = remotes
                    .iter()
                    .filter(|r| {
                        short.len() > r.len()
                            && short.starts_with(**r)
                            && short.as_bytes()[r.len()] == b'/'
                    })
                    .max_by_key(|r| r.len())
                    .map(|r| r.to_string())
                    .or_else(|| short.split_once('/').map(|(r, _)| r.to_owned()));
                let branch = match &remote {
                    Some(r) => short[r.len() + 1..].to_owned(),
                    None => short.to_owned(),
                };
                Ref {
                    name: name.to_owned(),
                    short: short.to_owned(),
                    kind: RefKind::Remote,
                    remote,
                    branch,
                    target,
                    upstream: None,
                }
            } else if let Some(short) = name.strip_prefix("refs/tags/") {
                Ref {
                    name: name.to_owned(),
                    short: short.to_owned(),
                    kind: RefKind::Tag,
                    remote: None,
                    branch: short.to_owned(),
                    target,
                    upstream: None,
                }
            } else {
                continue;
            };
            list.push(r);
        }
        let mut by_target: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, r) in list.iter().enumerate() {
            by_target.entry(r.target.clone()).or_default().push(i);
        }
        Refs {
            list,
            head,
            head_branch,
            by_target,
        }
    }

    /// Ссылки на коммит в порядке показа: текущая ветка, локальные, remote, теги.
    pub fn at(&self, id: &str) -> Vec<&Ref> {
        let mut refs: Vec<&Ref> = self
            .by_target
            .get(id)
            .map(|v| v.iter().map(|&i| &self.list[i]).collect())
            .unwrap_or_default();
        refs.sort_by_key(|r| (!self.is_current(r), r.kind as u8, r.short.clone()));
        refs
    }

    pub fn is_current(&self, r: &Ref) -> bool {
        r.kind == RefKind::Local && self.head_branch.as_deref() == Some(r.short.as_str())
    }

    pub fn local(&self, branch: &str) -> Option<&Ref> {
        self.list
            .iter()
            .find(|r| r.kind == RefKind::Local && r.short == branch)
    }

    /// Приоритет головы ветки для раскладки графа (меньше — левее).
    pub fn rank(&self, id: &str) -> u8 {
        let mut best = if self.head.as_deref() == Some(id) {
            2
        } else {
            6
        };
        for r in self.by_target.get(id).into_iter().flatten() {
            let r = &self.list[*r];
            let main = matches!(r.branch.as_str(), "main" | "master");
            let rank = match r.kind {
                RefKind::Local if main => 0,
                RefKind::Remote if main && r.remote.as_deref() == Some("origin") => 1,
                RefKind::Local => 3,
                RefKind::Remote => 4,
                RefKind::Tag => 5,
            };
            best = best.min(rank);
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_kinds_and_remotes() {
        let text = "refs/heads/main\0aaa\0\0refs/remotes/origin/main\0\n\
                    refs/heads/feature/x\0bbb\0\0\0\n\
                    refs/remotes/origin/HEAD\0aaa\0\0\0refs/remotes/origin/main\n\
                    refs/remotes/origin/main\0aaa\0\0\0\n\
                    refs/remotes/my/fork/topic\0ccc\0\0\0\n\
                    refs/tags/v1\0ttt\0bbb\0\0\n";
        let refs = Refs::parse(
            text,
            &["origin", "my/fork"],
            Some("aaa".into()),
            Some("main".into()),
        );
        assert_eq!(refs.list.len(), 5);
        let topic = refs
            .list
            .iter()
            .find(|r| r.short == "my/fork/topic")
            .unwrap();
        assert_eq!(topic.remote.as_deref(), Some("my/fork"));
        assert_eq!(topic.branch, "topic");
        let tag = refs.list.iter().find(|r| r.kind == RefKind::Tag).unwrap();
        assert_eq!(tag.target, "bbb");
        let at: Vec<&str> = refs.at("aaa").iter().map(|r| r.short.as_str()).collect();
        assert_eq!(at, ["main", "origin/main"]);
        let at: Vec<&str> = refs.at("bbb").iter().map(|r| r.short.as_str()).collect();
        assert_eq!(at, ["feature/x", "v1"]);
        assert_eq!(refs.rank("aaa"), 0);
        assert_eq!(refs.rank("bbb"), 3);
        assert_eq!(refs.rank("ccc"), 4);
        assert_eq!(refs.rank("zzz"), 6);
        assert_eq!(
            refs.local("main").unwrap().upstream.as_deref(),
            Some("refs/remotes/origin/main")
        );
    }
}
