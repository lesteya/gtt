mod common;

use common::Repo;
use gitea::graph::palette::Palette;
use gitea::term::session::Gfx;
use gitea::ui::app::{App, Focus, Screen};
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
    let mut term = Terminal::new(TestBackend::new(100, 18)).unwrap();
    let mut gfx = Gfx::Text(Palette::dark());
    term.draw(|f| app.render(f, &mut gfx)).unwrap();
    screen(&term)
}

#[test]
fn split_view_of_modified_file() {
    let r = Repo::new();
    let old: String = (1..=12).map(|i| format!("line {i}\n")).collect();
    r.commit_files("one", &[("src/a.txt", &old), ("b.txt", "b\n")]);
    let new = old
        .replace("line 3\n", "line three\n")
        .replace("line 6\n", "")
        .replace("line 10\n", "line 10\n\tinserted\n");
    r.commit_files("two", &[("src/a.txt", &new)]);
    let mut app = App::new(r.gitea(), Theme::default());
    app.load_sync();
    app.settle();
    draw(&mut app);
    app.handle_key(key(' '));
    app.handle_key(key('j'));
    app.handle_key(key(' '));
    app.settle();
    assert_eq!(app.screen, Screen::Diff);
    assert_eq!(app.focus, Focus::Split);
    // Курсор на первом изменении.
    assert_eq!(app.split.as_ref().unwrap().state.cursor, 2);
    assert_snapshot!("first_hunk", draw(&mut app));
    app.handle_key(key(']'));
    app.handle_key(key(']'));
    assert_eq!(app.split.as_ref().unwrap().state.cursor, 10);
    app.handle_key(key(']'));
    assert!(app.status.message.is_some());
    app.handle_key(key('['));
    assert_eq!(app.split.as_ref().unwrap().state.cursor, 5);
    // q — в дерево, ещё q — к графу.
    app.handle_key(key('q'));
    assert_eq!((app.screen, app.focus), (Screen::Diff, Focus::Tree));
    app.handle_key(key('q'));
    assert_eq!((app.screen, app.focus), (Screen::Log, Focus::Graph));
}

#[test]
fn split_view_is_highlighted_in_background() {
    let r = Repo::new();
    r.commit_files("one", &[("main.rs", "fn main() {\n    let a = 1;\n}\n")]);
    r.commit_files("two", &[("main.rs", "fn main() {\n    let a = 2;\n}\n")]);
    let mut app = App::new(r.gitea(), Theme::default());
    app.load_sync();
    app.settle();
    draw(&mut app);
    app.handle_key(key(' '));
    app.handle_key(key(' '));
    app.settle();
    assert_eq!(app.hl_cache.len(), 2, "обе стороны подсвечены");
    let mut term = Terminal::new(TestBackend::new(100, 18)).unwrap();
    let mut gfx = Gfx::Text(Palette::dark());
    term.draw(|f| app.render(f, &mut gfx)).unwrap();
    let buf = term.backend().buffer();
    // Ключевое слово `fn` в обеих панелях окрашено.
    let mut colored = 0;
    for y in 0..buf.area.height {
        for x in 0..buf.area.width - 1 {
            if buf[(x, y)].symbol() == "f" && buf[(x + 1, y)].symbol() == "n" {
                assert!(matches!(buf[(x, y)].fg, ratatui::style::Color::Rgb(..)));
                colored += 1;
            }
        }
    }
    assert_eq!(colored, 2);
}
