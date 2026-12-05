//! Вид «узкое дерево слева + широкий сплит-вью справа».

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};
use ratatui::widgets::Widget;

use crate::ui::app::{App, Focus, short};
use crate::ui::log_screen::{block, centered, hints};
use crate::ui::widgets::split_view::{self, Highlights};
use crate::ui::widgets::{file_tree, status_line};

pub fn render(app: &mut App, frame: &mut Frame) {
    let [main, status] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(frame.area());
    let tree_w = (main.width * 28 / 100).clamp(24, 50).min(main.width / 2);
    let [left, right] =
        Layout::horizontal([Constraint::Length(tree_w), Constraint::Min(10)]).areas(main);
    let theme = app.theme.clone();
    let focus = app.focus;
    let buf = frame.buffer_mut();

    let tree_title = match app.info.as_ref().zip(app.data()) {
        Some((i, d)) => format!("Файлы · {}", short(&d.log.commits[i.row].id)),
        None => "Файлы".to_owned(),
    };
    let tb = block(&tree_title, focus == Focus::Tree, &theme);
    let inner = tb.inner(left);
    tb.render(left, buf);
    if let Some(tree) = app.tree_mut() {
        file_tree::render(buf, inner, tree, &theme, focus == Focus::Tree, None);
    }

    let title = match &app.split {
        Some(s) => match &s.req.old_path {
            Some(old) => format!("{} ← {}", s.req.path, old),
            None => s.req.path.clone(),
        },
        None => String::new(),
    };
    let sb = block(&title, focus == Focus::Split, &theme);
    let inner = sb.inner(right);
    sb.render(right, buf);
    let hl = match app.split.as_ref().and_then(|s| s.diff.as_ref()) {
        Some(d) => app.highlights(d),
        None => [None, None],
    };
    if let Some(split) = app.split.as_mut() {
        match split.diff.as_ref() {
            Some(d) => split_view::render(
                buf,
                inner,
                d,
                &mut split.state,
                &theme,
                focus == Focus::Split,
                Highlights {
                    old: hl[0].as_deref().map(Vec::as_slice),
                    new: hl[1].as_deref().map(Vec::as_slice),
                },
            ),
            None => centered(buf, inner, "Загрузка…"),
        }
    }

    let busy = app.busy();
    status_line::render(buf, status, &app.status, &hints(app), busy, &theme);
}
