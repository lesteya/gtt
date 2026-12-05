//! Состояние приложения и цикл событий: один поток UI, фоновые воркеры.

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use anyhow::{Context, Result};
use ratatui::Frame;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::diff::align::Text;
use crate::diff::{self, DiffRequest, FileDiff};
use crate::dlog;
use crate::git::Git;
use crate::git::blob::Source;
use crate::git::changes::FileChange;
use crate::git::checkout::{self, Action, MenuItem, Outcome, Smart, Target};
use crate::git::commit::{self as git_commit, Plan};
use crate::highlight::{self, LineSpans};
use crate::history::{CommitInfo, LogData};
use crate::term::probe::GraphMode;
use crate::term::session::{Gfx, Session};
use crate::tree::Tree;
use crate::ui::commit_mode::{CommitState, StatusResult, worktree_request};
use crate::ui::theme::Theme;
use crate::ui::widgets::commit_list::ListState;
use crate::ui::widgets::split_view::SplitState;
use crate::ui::widgets::status_line::Status;
use crate::ui::{diff_screen, log_screen};
use crate::worker::Worker;

pub enum Load {
    Loading,
    Failed(String),
    Ready(Arc<LogData>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// Граф, дерево коммита и детали.
    Log,
    /// Узкое дерево слева и сплит-вью справа.
    Diff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Graph,
    Tree,
    Split,
}

/// Действие, для которого TUI приостанавливается.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum External {
    Edit { path: PathBuf, line: u32 },
    Commit(Plan),
}

pub struct SplitView {
    pub req: DiffRequest,
    /// Последний загруженный дифф (пока грузится новый — прежний).
    pub diff: Option<FileDiff>,
    pub state: SplitState,
    /// Новый дифф того же файла: сохранить курсор, а не прыгать к первому изменению.
    keep_cursor: bool,
}

impl SplitView {
    pub fn current(&self) -> Option<&FileDiff> {
        self.diff.as_ref().filter(|d| d.req == self.req)
    }
}

/// Попап поверх экрана.
#[derive(Debug, Clone)]
pub enum Popup {
    Menu {
        items: Vec<MenuItem>,
        cursor: usize,
    },
    /// git отказался из-за локальных изменений.
    Blocked {
        target: Target,
        files: Vec<String>,
        untracked: bool,
        cursor: usize,
    },
    ConfirmForce {
        target: Target,
        cursor: usize,
    },
    NewBranch {
        at: String,
        value: String,
        error: Option<String>,
    },
}

pub const BLOCKED_ITEMS: [&str; 3] = ["Smart Checkout", "Force Checkout", "Cancel"];
pub const FORCE_ITEMS: [&str; 2] = ["Force Checkout", "Cancel"];

/// Задание на подсветку: стороны диффа, которых нет в кэше.
pub struct HlJob {
    pub gen_: u64,
    pub items: Vec<(highlight::Key, Text)>,
}

type HlResult = Vec<(highlight::Key, Arc<Vec<LineSpans>>)>;

pub struct App {
    pub git: Git,
    pub theme: Theme,
    pub load: Load,
    loader: Option<Receiver<Result<LogData>>>,
    pub list: ListState,
    /// Детали и файлы выбранного коммита; пока грузятся новые, показываются прежние.
    pub info: Option<CommitInfo>,
    info_worker: Worker<(Arc<LogData>, usize), Result<CommitInfo>>,
    pub split: Option<SplitView>,
    diff_worker: Worker<DiffRequest, Result<FileDiff>>,
    hl_worker: Worker<HlJob, HlResult>,
    hl_gen: Arc<AtomicU64>,
    pub hl_cache: lru::LruCache<highlight::Key, Arc<Vec<LineSpans>>>,
    pub status: Status,
    pub popup: Option<Popup>,
    pub screen: Screen,
    pub focus: Focus,
    pub external: Option<External>,
    pub quit: bool,
    /// Режим `gitea commit`.
    pub commit: Option<CommitState>,
    pub(crate) status_loader: Option<Receiver<StatusResult>>,
}

pub fn short(id: &str) -> &str {
    &id[..id.len().min(8)]
}

impl App {
    pub fn new(git: Git, theme: Theme) -> App {
        let g = git.clone();
        let info_worker = Worker::spawn("details", move |(data, row): (Arc<LogData>, usize)| {
            CommitInfo::load(&g, &data, row)
        });
        let g = git.clone();
        let diff_worker = Worker::spawn("diff", move |req: DiffRequest| diff::load(&g, req));
        let hl_gen = Arc::new(AtomicU64::new(0));
        let current = hl_gen.clone();
        let light = theme.light;
        let hl_worker = Worker::spawn("highlight", move |job: HlJob| {
            let stop = || current.load(Ordering::Relaxed) != job.gen_;
            job.items
                .into_iter()
                .filter_map(|(key, text)| {
                    let spans = highlight::syntect::highlight(&text, &key.path, light, &stop)?;
                    Some((key, Arc::new(spans)))
                })
                .collect()
        });
        App {
            git,
            theme,
            load: Load::Loading,
            loader: None,
            list: ListState::default(),
            info: None,
            info_worker,
            split: None,
            diff_worker,
            hl_worker,
            hl_gen,
            hl_cache: lru::LruCache::new(NonZeroUsize::new(16).unwrap()),
            status: Status::default(),
            popup: None,
            screen: Screen::Log,
            focus: Focus::Graph,
            external: None,
            quit: false,
            commit: None,
            status_loader: None,
        }
    }

    /// Приложение в режиме `gitea commit`.
    pub fn new_commit(git: Git, theme: Theme) -> App {
        let mut app = App::new(git, theme);
        app.commit = Some(CommitState::empty());
        app.screen = Screen::Diff;
        app.focus = Focus::Tree;
        app
    }

    pub fn data(&self) -> Option<&Arc<LogData>> {
        match &self.load {
            Load::Ready(d) => Some(d),
            _ => None,
        }
    }

    /// Чтение лога в фоне.
    pub fn start_loading(&mut self) {
        let (tx, rx) = mpsc::channel();
        let git = self.git.clone();
        std::thread::Builder::new()
            .name("log".into())
            .spawn(move || {
                let _ = tx.send(LogData::load(&git));
            })
            .expect("не удалось запустить поток");
        self.loader = Some(rx);
        if self.data().is_none() {
            self.load = Load::Loading;
        }
    }

    /// Синхронная загрузка (тесты).
    pub fn load_sync(&mut self) {
        let r = LogData::load(&self.git);
        self.apply_loaded(r);
    }

    fn apply_loaded(&mut self, r: Result<LogData>) {
        match r {
            Ok(data) => {
                let prev = self
                    .data()
                    .and_then(|d| d.log.commits.get(self.list.selected))
                    .map(|c| c.id.clone());
                let data = Arc::new(data);
                let row = prev
                    .and_then(|id| data.log.row_of(&id))
                    .or_else(|| data.head_row())
                    .unwrap_or(0);
                dlog!("лог: {} коммитов", data.log.len());
                let len = data.log.len();
                self.load = Load::Ready(data);
                if self.list.height == 0 {
                    self.list.height = 20;
                }
                self.list.select(row, len);
                self.list.offset = row.saturating_sub(self.list.height / 3);
                self.list.scroll_into_view(len);
                self.info = None;
                self.request_info();
            }
            Err(e) => {
                if self.data().is_some() {
                    self.status.error(format!("{e:#}"));
                } else {
                    self.load = Load::Failed(format!("{e:#}"));
                }
            }
        }
    }

    fn request_info(&mut self) {
        if let Some(data) = self.data().cloned()
            && self.list.selected < data.log.len()
        {
            self.info_worker.request((data, self.list.selected));
        }
    }

    pub fn busy(&self) -> bool {
        self.loader.is_some()
            || self.status_loader.is_some()
            || self.info_worker.busy()
            || self.diff_worker.busy()
            || self.hl_worker.busy()
    }

    /// Применяет готовые результаты воркеров. `true`, если что-то изменилось.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(rx) = &self.loader {
            match rx.try_recv() {
                Ok(r) => {
                    self.loader = None;
                    self.apply_loaded(r);
                    changed = true;
                }
                Err(TryRecvError::Disconnected) => {
                    self.loader = None;
                    changed = true;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.status_loader {
            match rx.try_recv() {
                Ok(r) => {
                    self.status_loader = None;
                    self.apply_status(r);
                    changed = true;
                }
                Err(TryRecvError::Disconnected) => {
                    self.status_loader = None;
                    changed = true;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(r) = self.info_worker.try_recv() {
            self.apply_info(r);
            changed = true;
        }
        if let Some(r) = self.diff_worker.try_recv() {
            self.apply_diff(r);
            changed = true;
        }
        if let Some(r) = self.hl_worker.try_recv() {
            self.apply_highlight(r);
            changed = true;
        }
        changed
    }

    fn apply_highlight(&mut self, r: HlResult) {
        for (k, v) in r {
            self.hl_cache.put(k, v);
        }
    }

    /// Ключи подсветки сторон диффа (`None` — сторона без текста).
    pub fn hl_keys(d: &FileDiff) -> [Option<highlight::Key>; 2] {
        let old_path = d.req.old_path.as_deref().unwrap_or(&d.req.path);
        [(&d.old, old_path), (&d.new, d.req.path.as_str())].map(|(side, path)| {
            (!side.text.is_empty())
                .then(|| highlight::Key::for_side(&side.source, &side.text.text, path))
        })
    }

    /// Подсветка сторон из кэша.
    pub fn highlights(&self, d: &FileDiff) -> [Option<Arc<Vec<LineSpans>>>; 2] {
        Self::hl_keys(d).map(|k| k.and_then(|k| self.hl_cache.peek(&k).cloned()))
    }

    fn request_highlight(&mut self) {
        let Some(d) = self.split.as_ref().and_then(SplitView::current) else {
            return;
        };
        let keys = Self::hl_keys(d);
        let sides = [&d.old.text, &d.new.text];
        let mut items = Vec::new();
        for (k, text) in keys.into_iter().zip(sides) {
            if let Some(k) = k
                && !self.hl_cache.contains(&k)
                && !items.iter().any(|(i, _): &(highlight::Key, Text)| *i == k)
            {
                items.push((k, text.clone()));
            }
        }
        if items.is_empty() {
            return;
        }
        let gen_ = self.hl_gen.fetch_add(1, Ordering::Relaxed) + 1;
        self.hl_worker.request(HlJob { gen_, items });
    }

    fn apply_info(&mut self, r: Result<CommitInfo>) {
        match r {
            Ok(info) => self.info = Some(info),
            Err(e) => self.status.error(format!("{e:#}")),
        }
    }

    fn apply_diff(&mut self, r: Result<FileDiff>) {
        let Some(split) = self.split.as_mut() else {
            return;
        };
        match r {
            Ok(d) => {
                let len = d.aligned.rows.len();
                let first = d.aligned.hunks.first().copied().unwrap_or(0);
                split.diff = Some(d);
                if split.keep_cursor {
                    split.keep_cursor = false;
                    split.state.cursor = split.state.cursor.min(len.saturating_sub(1));
                    split.state.scroll_into_view(len);
                } else {
                    split.state = SplitState {
                        height: split.state.height,
                        ..SplitState::default()
                    };
                    split.state.goto(first, len);
                }
                self.request_highlight();
            }
            Err(e) => self.status.error(format!("{e:#}")),
        }
    }

    /// Ждёт завершения фоновой работы (тесты).
    pub fn settle(&mut self) {
        if let Some(rx) = self.loader.take()
            && let Ok(r) = rx.recv()
        {
            self.apply_loaded(r);
        }
        if let Some(rx) = self.status_loader.take()
            && let Ok(r) = rx.recv()
        {
            self.apply_status(r);
        }
        while self.info_worker.busy() {
            match self.info_worker.recv() {
                Some(r) => self.apply_info(r),
                None => break,
            }
        }
        while self.diff_worker.busy() {
            match self.diff_worker.recv() {
                Some(r) => self.apply_diff(r),
                None => break,
            }
        }
        while self.hl_worker.busy() {
            match self.hl_worker.recv() {
                Some(r) => self.apply_highlight(r),
                None => break,
            }
        }
    }

    pub fn handle_event(&mut self, ev: Event) {
        if let Event::Key(key) = ev
            && key.kind != KeyEventKind::Release
        {
            self.handle_key(key);
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.quit = true;
            return;
        }
        self.status.clear();
        if self.popup.is_some() {
            self.popup_key(key);
            return;
        }
        if self.focus != Focus::Graph && self.commit_key(key) {
            return;
        }
        match self.focus {
            Focus::Graph => self.graph_key(key),
            Focus::Tree => self.tree_key(key),
            Focus::Split => self.split_key(key),
        }
    }

    fn graph_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let len = self.data().map_or(0, |d| d.log.len());
        let before = self.list.selected;
        match key.code {
            KeyCode::Char('q') if !ctrl => self.quit = true,
            KeyCode::Char('j') | KeyCode::Down => self.list.move_by(1, len),
            KeyCode::Char('k') | KeyCode::Up => self.list.move_by(-1, len),
            KeyCode::Char('g') | KeyCode::Home => self.list.select(0, len),
            KeyCode::Char('G') | KeyCode::End => self.list.select(len.saturating_sub(1), len),
            KeyCode::Char('d') if ctrl => {
                let h = self.list.half_page() as isize;
                self.list.page_by(h, len)
            }
            KeyCode::Char('u') if ctrl => {
                let h = self.list.half_page() as isize;
                self.list.page_by(-h, len)
            }
            KeyCode::PageDown => {
                let h = self.list.height.max(1) as isize;
                self.list.page_by(h, len)
            }
            KeyCode::PageUp => {
                let h = self.list.height.max(1) as isize;
                self.list.page_by(-h, len)
            }
            KeyCode::Enter if len > 0 => self.open_menu(),
            KeyCode::Char(' ') if len > 0 => match &self.info {
                Some(info) if info.row == self.list.selected && info.tree.is_empty() => {
                    self.status.info("В коммите нет изменённых файлов")
                }
                _ => self.focus = Focus::Tree,
            },
            _ => {}
        }
        if self.list.selected != before {
            self.request_info();
        }
    }

    fn open_menu(&mut self) {
        let Some(data) = self.data() else { return };
        let id = &data.log.commits[self.list.selected].id;
        self.popup = Some(Popup::Menu {
            items: checkout::menu(&data.refs, id),
            cursor: 0,
        });
    }

    fn popup_key(&mut self, key: KeyEvent) {
        let Some(mut popup) = self.popup.take() else {
            return;
        };
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if let Popup::NewBranch { at, value, error } = &mut popup {
            match code {
                KeyCode::Esc => return,
                KeyCode::Enter => {
                    let name = value.trim().to_owned();
                    match checkout::check_branch_name(&self.git, &name) {
                        Ok(()) => {
                            let t = Target::NewBranch {
                                name,
                                at: at.clone(),
                            };
                            self.do_checkout(t);
                            return;
                        }
                        Err(e) => *error = Some(e),
                    }
                }
                KeyCode::Backspace => {
                    value.pop();
                    *error = None;
                }
                KeyCode::Char(c) if !ctrl => {
                    value.push(c);
                    *error = None;
                }
                _ => {}
            }
            self.popup = Some(popup);
            return;
        }
        let len = match &popup {
            Popup::Menu { items, .. } => items.len(),
            Popup::Blocked { .. } => BLOCKED_ITEMS.len(),
            Popup::ConfirmForce { .. } => FORCE_ITEMS.len(),
            Popup::NewBranch { .. } => 0,
        };
        let cursor = match &mut popup {
            Popup::Menu { cursor, .. }
            | Popup::Blocked { cursor, .. }
            | Popup::ConfirmForce { cursor, .. } => cursor,
            Popup::NewBranch { .. } => return,
        };
        match code {
            KeyCode::Esc | KeyCode::Char('q') => return,
            KeyCode::Char('j') | KeyCode::Down => *cursor = (*cursor + 1).min(len - 1),
            KeyCode::Char('k') | KeyCode::Up => *cursor = cursor.saturating_sub(1),
            KeyCode::Enter => {
                let i = *cursor;
                match popup {
                    Popup::Menu { items, .. } => match items[i].action.clone() {
                        Action::Checkout(t) => self.do_checkout(t),
                        Action::NewBranch(at) => {
                            self.popup = Some(Popup::NewBranch {
                                at,
                                value: String::new(),
                                error: None,
                            })
                        }
                    },
                    Popup::Blocked {
                        target, untracked, ..
                    } => match i {
                        0 => self.do_smart_checkout(target, untracked),
                        1 => self.popup = Some(Popup::ConfirmForce { target, cursor: 1 }),
                        _ => {}
                    },
                    Popup::ConfirmForce { target, .. } => {
                        if i == 0 {
                            self.do_force_checkout(target);
                        }
                    }
                    Popup::NewBranch { .. } => {}
                }
                return;
            }
            _ => {}
        }
        self.popup = Some(popup);
    }

    fn checked_out(&mut self, msg: String) {
        self.status.info(msg);
        self.screen = Screen::Log;
        self.focus = Focus::Graph;
        self.start_loading();
    }

    fn do_checkout(&mut self, target: Target) {
        match checkout::checkout(&self.git, &target, false) {
            Ok(Outcome::Done) => self.checked_out(target.done_message()),
            Ok(Outcome::Blocked { files, untracked }) => {
                self.popup = Some(Popup::Blocked {
                    target,
                    files,
                    untracked,
                    cursor: 0,
                })
            }
            Err(e) => self.status.error(checkout::error_text(&e)),
        }
    }

    fn do_smart_checkout(&mut self, target: Target, untracked: bool) {
        match checkout::smart_checkout(&self.git, &target, untracked) {
            Ok(Smart::Done) => self.checked_out(target.done_message()),
            Ok(Smart::Conflict(text)) => {
                self.checked_out(String::new());
                self.status.warn(format!(
                    "{}, но изменения вернулись с конфликтом; stash сохранён ({})",
                    target.done_message(),
                    text.lines()
                        .find(|l| l.contains("CONFLICT"))
                        .or_else(|| text.lines().find(|l| !l.trim().is_empty()))
                        .unwrap_or("")
                ));
            }
            Err(e) => self.status.error(checkout::error_text(&e)),
        }
    }

    fn do_force_checkout(&mut self, target: Target) {
        match checkout::checkout(&self.git, &target, true) {
            Ok(_) => self.checked_out(target.done_message()),
            Err(e) => self.status.error(checkout::error_text(&e)),
        }
    }

    fn tree_key(&mut self, key: KeyEvent) {
        if matches!(key.code, KeyCode::Char('q') | KeyCode::Esc) {
            self.screen = Screen::Log;
            self.focus = Focus::Graph;
            return;
        }
        let commit_mode = self.commit.is_some();
        let selected = self.list.selected;
        let tree = match (&mut self.commit, &mut self.info) {
            (Some(st), _) => &mut st.tree,
            // Файлы выбранного коммита ещё грузятся: клавиши не должны попасть в прежнее дерево.
            (None, Some(info)) if info.row == selected => &mut info.tree,
            _ => return,
        };
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => tree.move_by(1),
            KeyCode::Char('k') | KeyCode::Up => tree.move_by(-1),
            KeyCode::Char('g') | KeyCode::Home => tree.first(),
            KeyCode::Char('G') | KeyCode::End => tree.last(),
            KeyCode::Char('l') | KeyCode::Right => tree.enter(),
            KeyCode::Char('h') | KeyCode::Left => tree.leave(),
            KeyCode::Char(' ') | KeyCode::Enter => match tree.current_file().cloned() {
                Some(fc) if commit_mode => self.show_diff(worktree_request(&fc)),
                Some(fc) => self.open_split(&fc),
                None => tree.toggle(),
            },
            _ => {}
        }
    }

    fn split_len(&self) -> usize {
        self.split
            .as_ref()
            .and_then(SplitView::current)
            .map_or(0, |d| d.aligned.rows.len())
    }

    fn split_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let len = self.split_len();
        let Some(split) = self.split.as_mut() else {
            self.focus = Focus::Tree;
            return;
        };
        let st = &mut split.state;
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc if !ctrl => self.focus = Focus::Tree,
            KeyCode::Char('j') | KeyCode::Down => st.move_by(1, len),
            KeyCode::Char('k') | KeyCode::Up => st.move_by(-1, len),
            KeyCode::Char('g') | KeyCode::Home => st.goto(0, len),
            KeyCode::Char('G') | KeyCode::End => st.goto(len.saturating_sub(1), len),
            KeyCode::Char('d') if ctrl => {
                let h = st.half();
                st.page_by(h, len)
            }
            KeyCode::Char('u') if ctrl => {
                let h = st.half();
                st.page_by(-h, len)
            }
            KeyCode::PageDown => {
                let h = st.height.max(1) as isize;
                st.page_by(h, len)
            }
            KeyCode::PageUp => {
                let h = st.height.max(1) as isize;
                st.page_by(-h, len)
            }
            KeyCode::Char(']') | KeyCode::Char('[') => {
                let Some(d) = split.diff.as_ref().filter(|d| d.req == split.req) else {
                    return;
                };
                let next = key.code == KeyCode::Char(']');
                let target = if next {
                    d.aligned.next_hunk(split.state.cursor)
                } else {
                    d.aligned.prev_hunk(split.state.cursor)
                };
                match target {
                    Some(row) => split.state.goto(row, len),
                    None => self.status.info(if next {
                        "Дальше изменений нет"
                    } else {
                        "Выше изменений нет"
                    }),
                }
            }
            KeyCode::Enter => self.edit_current(),
            _ => {}
        }
    }

    /// Enter в сплите: файл рабочей копии в редакторе на строке под курсором.
    fn edit_current(&mut self) {
        let Some(split) = &self.split else { return };
        let Some(d) = split.current() else { return };
        let path = self.git.root().join(&d.req.path);
        if self.commit.is_some() && d.new.source == Source::None {
            self.status.warn(format!("Файл {} удалён", d.req.path));
            return;
        }
        if !path.is_file() {
            self.status
                .warn(format!("Файла {} нет в рабочей копии", d.req.path));
            return;
        }
        let line = d.aligned.editor_line(split.state.cursor);
        self.external = Some(External::Edit { path, line });
    }

    fn open_split(&mut self, fc: &FileChange) {
        let Some(data) = self.data() else { return };
        let Some(info) = &self.info else { return };
        let commit = &data.log.commits[info.row];
        let old_label = commit.parents.first().map_or("—".to_owned(), |&p| {
            short(&data.log.commits[p].id).to_owned()
        });
        let req = DiffRequest {
            path: fc.path.clone(),
            old_path: fc.old_path.clone(),
            old: fc.old_id.clone().map_or(Source::None, Source::Blob),
            new: fc.new_id.clone().map_or(Source::None, Source::Blob),
            old_label,
            new_label: short(&commit.id).to_owned(),
            submodule: fc.is_submodule(),
        };
        self.show_diff(req);
    }

    pub fn show_diff(&mut self, req: DiffRequest) {
        self.set_diff(req, false);
        self.screen = Screen::Diff;
        self.focus = Focus::Split;
    }

    /// Перечитать дифф того же файла, сохранив курсор и фокус.
    pub fn reload_diff(&mut self, req: DiffRequest) {
        self.set_diff(req, true);
    }

    fn set_diff(&mut self, req: DiffRequest, keep_cursor: bool) {
        match self.split.as_mut() {
            Some(s) => {
                s.req = req.clone();
                s.keep_cursor = keep_cursor;
            }
            None => {
                self.split = Some(SplitView {
                    req: req.clone(),
                    diff: None,
                    state: SplitState::default(),
                    keep_cursor: false,
                })
            }
        }
        // Содержимое рабочей копии могло измениться: кэш подсветки по хешу текста сам это учтёт.
        self.diff_worker.request(req);
    }

    /// Дерево, которое показывается на текущем экране.
    pub fn tree_mut(&mut self) -> Option<&mut Tree<FileChange>> {
        match &mut self.commit {
            Some(st) => Some(&mut st.tree),
            None => self.info.as_mut().map(|i| &mut i.tree),
        }
    }

    pub fn after_external(&mut self, ext: &External, r: Result<bool>) {
        match (ext, r) {
            (_, Err(e)) => self.status.error(format!("{e:#}")),
            (External::Commit(_), Ok(true)) => self.status.info(format!(
                "Коммит создан: {}",
                git_commit::last_commit(&self.git)
            )),
            (External::Commit(_), Ok(false)) => self.status.warn("Коммит не создан"),
            (External::Edit { .. }, Ok(_)) => {}
        }
        if self.commit.is_some() {
            self.start_status();
        }
    }

    pub fn render(&mut self, frame: &mut Frame, gfx: &mut Gfx) {
        if self.commit.is_some() {
            self.screen = Screen::Diff;
        }
        match self.screen {
            Screen::Log => log_screen::render(self, frame, gfx),
            Screen::Diff => diff_screen::render(self, frame),
        }
        self.render_popup(frame);
    }

    fn render_popup(&self, frame: &mut Frame) {
        use crate::ui::widgets::popup;
        let Some(p) = &self.popup else { return };
        let area = frame.area();
        let buf = frame.buffer_mut();
        let theme = &self.theme;
        match p {
            Popup::Menu { items, cursor } => {
                let labels: Vec<String> = items.iter().map(|i| i.label.clone()).collect();
                popup::render_choice(buf, area, "Действия", &[], &labels, *cursor, theme);
            }
            Popup::Blocked { files, cursor, .. } => {
                let mut body =
                    vec!["Checkout невозможен: будут перезаписаны локальные изменения".to_owned()];
                const MAX: usize = 8;
                body.extend(files.iter().take(MAX).map(|f| format!("  {f}")));
                if files.len() > MAX {
                    body.push(format!("  … и ещё {}", files.len() - MAX));
                }
                let items: Vec<String> = BLOCKED_ITEMS.iter().map(|s| s.to_string()).collect();
                popup::render_choice(
                    buf,
                    area,
                    "Локальные изменения",
                    &body,
                    &items,
                    *cursor,
                    theme,
                );
            }
            Popup::ConfirmForce { cursor, .. } => {
                let body = vec![
                    "Незакоммиченные изменения отслеживаемых файлов и мешающие".to_owned(),
                    "untracked-файлы будут потеряны безвозвратно.".to_owned(),
                ];
                let items: Vec<String> = FORCE_ITEMS.iter().map(|s| s.to_string()).collect();
                popup::render_choice(buf, area, "Force Checkout", &body, &items, *cursor, theme);
            }
            Popup::NewBranch { at, value, error } => {
                popup::render_input(
                    buf,
                    area,
                    "New Branch",
                    &format!("Имя ветки от {}:", short(at)),
                    value,
                    error.as_deref(),
                    theme,
                );
            }
        }
    }
}

/// Редактор: `GITEA_EDITOR` или nvim.
pub fn editor() -> String {
    std::env::var("GITEA_EDITOR")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "nvim".to_owned())
}

/// Внешнее действие при приостановленном TUI. `Ok(false)` — действие не удалось
/// (вывод остаётся на экране до Enter).
pub fn run_external(git: &Git, ext: &External) -> Result<bool> {
    match ext {
        External::Commit(plan) => {
            let ok = git_commit::run(git, plan)?;
            if !ok {
                use std::io::Write;
                print!("\nКоммит не создан. Enter — вернуться в gitea ");
                let _ = std::io::stdout().flush();
                let mut line = String::new();
                let _ = std::io::stdin().read_line(&mut line);
            }
            Ok(ok)
        }
        External::Edit { path, line } => {
            let ed = editor();
            let st = Command::new(&ed)
                .arg(format!("+{line}"))
                .arg("--")
                .arg(path)
                .current_dir(git.root())
                .envs(git.env().iter().map(|(k, v)| (k, v)))
                .status()
                .with_context(|| format!("не удалось запустить {ed}"))?;
            if !st.success() {
                dlog!("{ed} завершился с {st}");
            }
            Ok(st.success())
        }
    }
}

/// Режим `gitea commit`.
pub fn run_commit(git: Git, mode: GraphMode) -> Result<()> {
    let mut session = Session::start(mode)?;
    let theme = Theme::new(session.probe.bg);
    let mut app = App::new_commit(git, theme);
    app.start_status();
    let res = event_loop(&mut session, &mut app);
    let fin = session.finish();
    res.and(fin)
}

/// Режим лога: `gitea`.
pub fn run_log(git: Git, mode: GraphMode) -> Result<()> {
    let mut session = Session::start(mode)?;
    let theme = Theme::new(session.probe.bg);
    let mut app = App::new(git, theme);
    app.start_loading();
    let res = event_loop(&mut session, &mut app);
    let fin = session.finish();
    res.and(fin)
}

fn event_loop(session: &mut Session, app: &mut App) -> Result<()> {
    let mut dirty = true;
    loop {
        if app.poll() {
            dirty = true;
        }
        if dirty {
            session.draw(|f, gfx| app.render(f, gfx))?;
            dirty = false;
        }
        if app.quit {
            return Ok(());
        }
        if let Some(ext) = app.external.take() {
            let git = app.git.clone();
            let r = session.suspend(|| run_external(&git, &ext))?;
            app.after_external(&ext, r);
            dirty = true;
            continue;
        }
        let timeout = if app.busy() {
            Duration::from_millis(15)
        } else {
            Duration::from_millis(500)
        };
        if event::poll(timeout)? {
            loop {
                let ev = event::read()?;
                if let Event::Resize(..) = ev {
                    session.recheck_cell()?;
                }
                app.handle_event(ev);
                dirty = true;
                if app.quit || app.external.is_some() || !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
    }
}
