mod common;

use common::Repo;
use gitea::graph::palette::Palette;
use gitea::term::session::Gfx;
use gitea::ui::app::{App, External, Focus};
use gitea::ui::theme::Theme;
use insta::assert_snapshot;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn screen(term: &Terminal<TestBackend>) -> String {
    let buf = term.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        let mut line = String::new();
        for x in 0..buf.area.width {
            line.push_str(buf[(x, y)].symbol());
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

fn key(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
}

fn draw(app: &mut App) -> String {
    let mut term = Terminal::new(TestBackend::new(100, 16)).unwrap();
    let mut gfx = Gfx::Text(Palette::dark());
    term.draw(|f| app.render(f, &mut gfx)).unwrap();
    screen(&term)
}

fn fixture() -> Repo {
    let r = Repo::new();
    r.commit_files(
        "base",
        &[
            ("src/a.rs", "fn a() {}\n"),
            ("src/b.rs", "fn b() {}\n"),
            ("gone.txt", "x\n"),
        ],
    );
    r.write("src/a.rs", "fn a() { 1 }\n");
    r.write("src/new.rs", "fn new() {}\n");
    r.git(&["add", "src/new.rs"]);
    r.write("notes.txt", "untracked\n");
    std::fs::remove_file(r.path().join("gone.txt")).unwrap();
    r
}

#[test]
fn checkboxes_and_split() {
    let r = fixture();
    let mut app = App::new_commit(r.gitea(), Theme::default());
    app.start_status();
    app.settle();
    assert_snapshot!("initial", draw(&mut app));
    // Курсор на src/: x снимает галочки со всей папки, a — ставит всем.
    app.handle_key(key('x'));
    assert_snapshot!("src_unchecked", draw(&mut app));
    app.handle_key(key('a'));
    let st = app.commit.as_ref().unwrap();
    assert_eq!(st.checked.len(), 4);
    app.handle_key(key('a'));
    assert!(app.commit.as_ref().unwrap().checked.is_empty());
    // c без отмеченных — сообщение, коммит не запускается.
    app.handle_key(key('c'));
    assert!(app.external.is_none());
    assert!(app.status.message.is_some());
    // Открыть файл: j на a.rs, пробел.
    app.handle_key(key('j'));
    app.handle_key(key(' '));
    app.settle();
    assert_eq!(app.focus, Focus::Split);
    // x в сплите отмечает показанный файл.
    app.handle_key(key('x'));
    assert!(app.commit.as_ref().unwrap().checked.contains("src/a.rs"));
    assert_snapshot!("split", draw(&mut app));
    // q в сплите — к дереву, Esc в дереве ничего не делает, q в дереве — выход.
    app.handle_key(key('q'));
    assert_eq!(app.focus, Focus::Tree);
    app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(!app.quit);
    app.handle_key(key('c'));
    match &app.external {
        Some(External::Commit(plan)) => assert_eq!(plan.paths, ["src/a.rs"]),
        other => panic!("{other:?}"),
    }
    app.external = None;
    app.handle_key(key('q'));
    assert!(app.quit);
}

#[test]
fn reload_keeps_checks_for_remaining_paths() {
    let r = fixture();
    let mut app = App::new_commit(r.gitea(), Theme::default());
    app.start_status();
    app.settle();
    let st = app.commit.as_mut().unwrap();
    st.checked.remove("src/a.rs");
    st.checked.insert("notes.txt".into());
    r.write("src/b.rs", "fn b() { 2 }\n");
    r.write("other.txt", "new untracked\n");
    app.handle_key(key('r'));
    app.settle();
    let st = app.commit.as_ref().unwrap();
    let mut checked: Vec<&str> = st.checked.iter().map(String::as_str).collect();
    checked.sort();
    // a.rs остался без галочки, notes.txt — с галочкой; новые b.rs отмечен, other.txt — нет.
    assert_eq!(checked, ["gone.txt", "notes.txt", "src/b.rs", "src/new.rs"]);
}
