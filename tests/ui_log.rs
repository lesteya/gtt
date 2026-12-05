mod common;

use common::Repo;
use gitea::graph::palette::Palette;
use gitea::term::session::Gfx;
use gitea::ui::app::App;
use gitea::ui::theme::Theme;
use insta::assert_snapshot;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

pub fn screen(term: &Terminal<TestBackend>) -> String {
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

fn fixture() -> Repo {
    let r = Repo::new();
    r.commit("c1");
    r.commit("c2");
    r.checkout_new("feature");
    r.commit("f1");
    r.commit("f2");
    r.checkout("main");
    r.commit("c3");
    r.merge("merge feature", &["feature"]);
    r.git(&["tag", "v1"]);
    r.commit("c4");
    r
}

fn key(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
}

fn draw(app: &mut App, gfx: &mut Gfx) -> String {
    let mut term = Terminal::new(TestBackend::new(110, 16)).unwrap();
    term.draw(|f| app.render(f, gfx)).unwrap();
    screen(&term)
}

#[test]
fn log_screen_text_graph() {
    let r = fixture();
    let mut app = App::new(r.gitea(), Theme::default());
    let mut gfx = Gfx::Text(Palette::dark());
    app.load_sync();
    app.settle();
    // Первый рендер задаёт высоту списка.
    draw(&mut app, &mut gfx);
    assert_snapshot!("start", draw(&mut app, &mut gfx));
    app.handle_key(key('j'));
    app.handle_key(key('j'));
    app.settle();
    assert_snapshot!("after_jj", draw(&mut app, &mut gfx));
}

#[test]
fn space_opens_tree_and_q_returns() {
    let r = Repo::new();
    r.commit_files(
        "files",
        &[
            ("src/ui/app.rs", "1"),
            ("src/main.rs", "2"),
            ("README.md", "3"),
        ],
    );
    let mut app = App::new(r.gitea(), Theme::default());
    let mut gfx = Gfx::Text(Palette::dark());
    app.load_sync();
    app.settle();
    draw(&mut app, &mut gfx);
    app.handle_key(key(' '));
    assert_eq!(app.focus, gitea::ui::app::Focus::Tree);
    app.handle_key(key('j'));
    app.handle_key(key('j'));
    assert_snapshot!("tree_focus", draw(&mut app, &mut gfx));
    app.handle_key(key('h'));
    assert_snapshot!("tree_collapsed", draw(&mut app, &mut gfx));
    app.handle_key(key('q'));
    assert_eq!(app.focus, gitea::ui::app::Focus::Graph);
}
