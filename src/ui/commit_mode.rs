//! Режим `gitea commit`: дерево изменений рабочей копии с галочками, коммит отмеченных.

use std::collections::HashSet;
use std::sync::mpsc;

use anyhow::Result;
use ratatui::crossterm::event::{KeyCode, KeyEvent};

use crate::diff::DiffRequest;
use crate::git::Git;
use crate::git::blob::Source;
use crate::git::changes::{self, FileChange};
use crate::git::commit;
use crate::tree::Tree;
use crate::ui::app::{App, External, Focus};
use crate::ui::widgets::file_tree::Check;

pub struct CommitState {
    pub tree: Tree<FileChange>,
    /// Отмеченные пути; живут только внутри gitea.
    pub checked: HashSet<String>,
    pub in_progress: Option<&'static str>,
    pub loaded: bool,
}

pub type StatusResult = Result<(Vec<FileChange>, Option<&'static str>)>;

pub fn load_status(git: &Git) -> StatusResult {
    let files = changes::worktree_changes(git)?;
    Ok((files, commit::in_progress(git)))
}

impl CommitState {
    pub fn empty() -> CommitState {
        CommitState {
            tree: Tree::build(Vec::new()),
            checked: HashSet::new(),
            in_progress: None,
            loaded: false,
        }
    }

    pub fn check_of(&self, node: usize) -> Check {
        let files = self.tree.files_under(node);
        let on = files
            .iter()
            .filter(|&&i| self.checked.contains(&self.tree.node(i).path))
            .count();
        match on {
            0 => Check::Off,
            n if n == files.len() => Check::On,
            _ => Check::Partial,
        }
    }

    fn set(&mut self, nodes: &[usize], on: bool) {
        for &i in nodes {
            let p = self.tree.node(i).path.clone();
            if on {
                self.checked.insert(p);
            } else {
                self.checked.remove(&p);
            }
        }
    }

    /// `x` на файле или папке.
    pub fn toggle(&mut self, node: usize) {
        let files = self.tree.files_under(node);
        let on = self.check_of(node) != Check::On;
        self.set(&files, on);
    }

    /// `a` — все файлы.
    pub fn toggle_all(&mut self) {
        let files = self.tree.all_files();
        let all = files
            .iter()
            .all(|&i| self.checked.contains(&self.tree.node(i).path));
        self.set(&files, !all);
    }

    pub fn checked_files(&self) -> Vec<&FileChange> {
        self.tree
            .all_files()
            .into_iter()
            .filter(|&i| self.checked.contains(&self.tree.node(i).path))
            .filter_map(|i| self.tree.node(i).file())
            .collect()
    }

    /// Новый список изменений: галочки сохраняются для оставшихся путей,
    /// новые файлы отмечены, кроме untracked.
    pub fn replace(&mut self, files: Vec<FileChange>, in_progress: Option<&'static str>) {
        let known: HashSet<String> = self
            .tree
            .all_files()
            .into_iter()
            .map(|i| self.tree.node(i).path.clone())
            .collect();
        let cursor_path = self.tree.current().map(|i| self.tree.node(i).path.clone());
        let collapsed = self.tree.collapsed_dirs();
        let mut checked = HashSet::new();
        for f in &files {
            let on = if self.loaded && known.contains(&f.path) {
                self.checked.contains(&f.path)
            } else {
                f.status != '?'
            };
            if on {
                checked.insert(f.path.clone());
            }
        }
        let mut tree = Tree::build(files.into_iter().map(|f| (f.path.clone(), f)));
        tree.collapse_paths(&collapsed);
        if let Some(p) = cursor_path {
            tree.reveal(&p);
        }
        self.tree = tree;
        self.checked = checked;
        self.in_progress = in_progress;
        self.loaded = true;
    }
}

impl App {
    pub fn is_commit_mode(&self) -> bool {
        self.commit.is_some()
    }

    /// Перечитать статус в фоне.
    pub fn start_status(&mut self) {
        let (tx, rx) = mpsc::channel();
        let git = self.git.clone();
        std::thread::Builder::new()
            .name("status".into())
            .spawn(move || {
                let _ = tx.send(load_status(&git));
            })
            .expect("не удалось запустить поток");
        self.status_loader = Some(rx);
    }

    pub fn apply_status(&mut self, r: StatusResult) {
        let Some(st) = self.commit.as_mut() else {
            return;
        };
        match r {
            Ok((files, in_progress)) => {
                st.replace(files, in_progress);
                if let Some(op) = in_progress {
                    self.status.warn(format!(
                        "Идёт {op}: частичный коммит невозможен, отмеченные файлы будут добавлены через git add"
                    ));
                }
                self.refresh_split();
            }
            Err(e) => self.status.error(format!("{e:#}")),
        }
    }

    /// После перечитывания: сплит показывает актуальное содержимое файла или закрывается.
    fn refresh_split(&mut self) {
        let Some(split) = &self.split else { return };
        let path = split.req.path.clone();
        let fc = self.commit.as_ref().and_then(|st| {
            st.tree
                .all_files()
                .into_iter()
                .find(|&i| st.tree.node(i).path == path)
                .and_then(|i| st.tree.node(i).file().cloned())
        });
        match fc {
            Some(fc) => self.reload_diff(worktree_request(&fc)),
            None => {
                self.split = None;
                self.focus = Focus::Tree;
            }
        }
    }

    /// Клавиши режима коммита, общие для дерева и сплита. `true` — обработано.
    pub fn commit_key(&mut self, key: KeyEvent) -> bool {
        let Some(st) = self.commit.as_mut() else {
            return false;
        };
        match key.code {
            KeyCode::Char('x') => {
                let node = match self.focus {
                    Focus::Split => self.split.as_ref().and_then(|s| {
                        st.tree
                            .all_files()
                            .into_iter()
                            .find(|&i| st.tree.node(i).path == s.req.path)
                    }),
                    _ => st.tree.current(),
                };
                if let Some(n) = node {
                    st.toggle(n);
                }
            }
            KeyCode::Char('a') => st.toggle_all(),
            KeyCode::Char('r') => self.start_status(),
            KeyCode::Char('c') => {
                let files = st.checked_files();
                if files.is_empty() {
                    self.status.warn("Нет отмеченных файлов");
                } else {
                    let plan = commit::plan(&files, false, st.in_progress);
                    self.external = Some(External::Commit(plan));
                }
            }
            KeyCode::Char('A') => {
                let files = st.checked_files();
                let plan = commit::plan(&files, true, st.in_progress);
                self.external = Some(External::Commit(plan));
            }
            KeyCode::Char('q') if self.focus == Focus::Tree => self.quit = true,
            KeyCode::Esc if self.focus == Focus::Tree => {}
            _ => return false,
        }
        true
    }
}

/// Сплит «HEAD против рабочей копии».
pub fn worktree_request(fc: &FileChange) -> DiffRequest {
    DiffRequest {
        path: fc.path.clone(),
        old_path: fc.old_path.clone(),
        old: fc.old_id.clone().map_or(Source::None, Source::Blob),
        new: if fc.status == 'D' {
            Source::None
        } else {
            Source::Worktree(fc.path.clone())
        },
        old_label: "HEAD".to_owned(),
        new_label: "рабочая копия".to_owned(),
        submodule: fc.is_submodule(),
    }
}
