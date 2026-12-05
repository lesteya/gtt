//! Чтение истории: `git log` → список коммитов с индексами строк родителей.

use std::collections::HashMap;

use anyhow::Result;

use super::Git;
use super::refs::Refs;

/// Коммит в порядке вывода лога (дети раньше родителей).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    /// Индексы строк родителей в том же логе. Родители вне загруженного набора
    /// (shallow clone) отброшены.
    pub parents: Vec<usize>,
    pub author: String,
    pub date: String,
    pub subject: String,
}

#[derive(Debug, Clone, Default)]
pub struct Log {
    pub commits: Vec<Commit>,
    index: HashMap<String, usize>,
}

const FORMAT: &str = "--format=%H%x00%P%x00%an%x00%ad%x00%s";

impl Log {
    /// Читает весь лог: HEAD, локальные и удалённые ветки, теги.
    pub fn load(git: &Git, refs: &Refs) -> Result<Log> {
        let mut args = vec![
            "log",
            "--date-order",
            "--date=format-local:%Y-%m-%d %H:%M",
            FORMAT,
        ];
        if refs.head.is_some() {
            args.push("HEAD");
        }
        args.extend(["--branches", "--remotes", "--tags", "--"]);
        let out = git.run(&args)?;
        Ok(Log::parse(&out))
    }

    /// Разбирает вывод `git log` в формате [`FORMAT`].
    pub fn parse(data: &[u8]) -> Log {
        struct Raw<'a> {
            id: &'a str,
            parents: &'a str,
            rest: [&'a str; 3],
        }
        let text = String::from_utf8_lossy(data);
        let raw: Vec<Raw> = text
            .split('\n')
            .filter(|line| !line.is_empty())
            .filter_map(|line| {
                let mut f = line.splitn(5, '\0');
                Some(Raw {
                    id: f.next()?,
                    parents: f.next()?,
                    rest: [f.next()?, f.next()?, f.next().unwrap_or("")],
                })
            })
            .collect();
        let index: HashMap<String, usize> = raw
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id.to_owned(), i))
            .collect();
        let commits = raw
            .iter()
            .enumerate()
            .map(|(row, r)| {
                let mut parents: Vec<usize> = Vec::new();
                for p in r.parents.split(' ').filter(|p| !p.is_empty()) {
                    if let Some(&pr) = index.get(p)
                        && pr > row
                        && !parents.contains(&pr)
                    {
                        parents.push(pr);
                    }
                }
                Commit {
                    id: r.id.to_owned(),
                    parents,
                    author: r.rest[0].to_owned(),
                    date: r.rest[1].to_owned(),
                    subject: r.rest[2].to_owned(),
                }
            })
            .collect();
        Log { commits, index }
    }

    pub fn len(&self) -> usize {
        self.commits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commits.is_empty()
    }

    pub fn row_of(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    /// Дети каждого коммита (обратные рёбра).
    pub fn children(&self) -> Vec<Vec<usize>> {
        let mut children = vec![Vec::new(); self.commits.len()];
        for (row, c) in self.commits.iter().enumerate() {
            for &p in &c.parents {
                children[p].push(row);
            }
        }
        children
    }

    /// Строки, из которых достижим коммит `row`, то есть его потомки вместе с ним самим.
    pub fn descendants(&self, children: &[Vec<usize>], row: usize) -> Vec<bool> {
        let mut seen = vec![false; self.commits.len()];
        let mut stack = vec![row];
        seen[row] = true;
        while let Some(r) = stack.pop() {
            for &c in &children[r] {
                if !seen[c] {
                    seen[c] = true;
                    stack.push(c);
                }
            }
        }
        seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_maps_parents_to_rows() {
        let data = b"c\0b a\0Ann\x002026-01-01 10:00\0merge\n\
                     b\0a\0Bob\x002026-01-01 09:00\0second\n\
                     a\0zz\0Ann\x002026-01-01 08:00\0first: with\0nul\n";
        let log = Log::parse(data);
        assert_eq!(log.len(), 3);
        assert_eq!(log.commits[0].parents, vec![1, 2]);
        assert_eq!(log.commits[1].parents, vec![2]);
        assert_eq!(log.commits[2].parents, Vec::<usize>::new());
        assert_eq!(log.commits[2].subject, "first: with\0nul");
        assert_eq!(log.commits[1].author, "Bob");
        assert_eq!(log.row_of("b"), Some(1));
        let children = log.children();
        assert_eq!(children[2], vec![0, 1]);
        assert_eq!(log.descendants(&children, 1), vec![true, true, false]);
    }
}
