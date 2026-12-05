//! Состояние приложения и цикл событий: один поток UI, фоновые воркеры.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use anyhow::Result;
use ratatui::Frame;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::dlog;
use crate::git::Git;
use crate::history::{CommitInfo, LogData};
use crate::term::probe::GraphMode;
use crate::term::session::{Gfx, Session};
use crate::ui::log_screen;
use crate::ui::theme::Theme;
use crate::ui::widgets::commit_list::ListState;
use crate::ui::widgets::status_line::Status;
use crate::worker::Worker;

pub enum Load {
    Loading,
    Failed(String),
    Ready(Arc<LogData>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Graph,
    Tree,
}

pub struct App {
    pub git: Git,
    pub theme: Theme,
    pub load: Load,
    loader: Option<Receiver<Result<LogData>>>,
    pub list: ListState,
    /// Детали и файлы выбранного коммита; пока грузятся новые, показываются прежние.
    pub info: Option<CommitInfo>,
    info_worker: Worker<(Arc<LogData>, usize), Result<CommitInfo>>,
    pub status: Status,
    pub focus: Focus,
    pub quit: bool,
}

impl App {
    pub fn new(git: Git, theme: Theme) -> App {
        let g = git.clone();
        let info_worker = Worker::spawn("details", move |(data, row): (Arc<LogData>, usize)| {
            CommitInfo::load(&g, &data, row)
        });
        App {
            git,
            theme,
            load: Load::Loading,
            loader: None,
            list: ListState::default(),
            info: None,
            info_worker,
            status: Status::default(),
            focus: Focus::Graph,
            quit: false,
        }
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
                self.load = Load::Ready(data);
                let len = self.data().map_or(0, |d| d.log.len());
                if self.list.height == 0 {
                    self.list.height = 20;
                }
                self.list.select(row, len);
                // Выбранную строку — ближе к середине окна при старте.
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
        self.loader.is_some() || self.info_worker.busy()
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
        if let Some(r) = self.info_worker.try_recv() {
            self.apply_info(r);
            changed = true;
        }
        changed
    }

    fn apply_info(&mut self, r: Result<CommitInfo>) {
        match r {
            Ok(info) => self.info = Some(info),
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
        while self.info_worker.busy() {
            match self.info_worker.recv() {
                Some(r) => self.apply_info(r),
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
        match self.focus {
            Focus::Graph => self.graph_key(key),
            Focus::Tree => self.tree_key(key),
        }
    }

    fn tree_key(&mut self, key: KeyEvent) {
        let Some(info) = self.info.as_mut() else {
            self.focus = Focus::Graph;
            return;
        };
        let tree = &mut info.tree;
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.focus = Focus::Graph,
            KeyCode::Char('j') | KeyCode::Down => tree.move_by(1),
            KeyCode::Char('k') | KeyCode::Up => tree.move_by(-1),
            KeyCode::Char('g') | KeyCode::Home => tree.first(),
            KeyCode::Char('G') | KeyCode::End => tree.last(),
            KeyCode::Char('l') | KeyCode::Right => tree.enter(),
            KeyCode::Char('h') | KeyCode::Left => tree.leave(),
            KeyCode::Char(' ') => {
                if tree.current_file().is_none() {
                    tree.toggle();
                }
            }
            _ => {}
        }
    }

    fn graph_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let len = self.data().map_or(0, |d| d.log.len());
        let before = self.list.selected;
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc if !ctrl => {
                if key.code == KeyCode::Char('q') {
                    self.quit = true;
                }
            }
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

    pub fn render(&mut self, frame: &mut Frame, gfx: &mut Gfx) {
        log_screen::render(self, frame, gfx);
    }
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
                if app.quit || !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
    }
}
