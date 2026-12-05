//! Экран лога: слева граф и список коммитов, справа вверху файлы, справа внизу детали.

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::text::Line;
use ratatui::widgets::{Block, BorderType, Paragraph, Widget, Wrap};

use crate::term::session::Gfx;
use crate::ui::app::{App, Focus, Load};
use crate::ui::theme::Theme;
use crate::ui::widgets::{commit_list, details, status_line};

pub fn block<'a>(title: &'a str, focused: bool, theme: &Theme) -> Block<'a> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(if focused {
            theme.border_focus()
        } else {
            theme.border()
        })
        .title(Line::styled(format!(" {title} "), theme.title(focused)))
}

pub fn hints(app: &App) -> Vec<(&'static str, &'static str)> {
    match app.focus {
        Focus::Graph => vec![
            ("j/k", "коммит"),
            ("g/G", "начало/конец"),
            ("^d/^u", "полстраницы"),
            ("q", "выход"),
        ],
    }
}

pub fn render(app: &mut App, frame: &mut Frame, gfx: &mut Gfx) {
    let [main, status] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(frame.area());
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(62), Constraint::Percentage(38)]).areas(main);
    let [files, info] =
        Layout::vertical([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(right);
    let theme = app.theme.clone();
    let buf = frame.buffer_mut();

    let title = match app.data() {
        Some(d) => match &d.refs.head_branch {
            Some(b) => format!("Лог · {b}"),
            None => "Лог · detached HEAD".to_owned(),
        },
        None => "Лог".to_owned(),
    };
    let lb = block(&title, app.focus == Focus::Graph, &theme);
    let inner = lb.inner(left);
    lb.render(left, buf);
    match &app.load {
        Load::Loading => centered(buf, inner, "Загрузка истории…"),
        Load::Failed(e) => Paragraph::new(format!("Не удалось прочитать историю:\n{e}"))
            .style(theme.error())
            .wrap(Wrap { trim: false })
            .render(inner, buf),
        Load::Ready(data) => {
            if data.log.is_empty() {
                centered(buf, inner, "В репозитории нет коммитов");
            } else {
                let data = data.clone();
                commit_list::render(
                    buf,
                    inner,
                    &data,
                    &mut app.list,
                    &theme,
                    gfx,
                    app.focus == Focus::Graph,
                );
            }
        }
    }

    let fb = block("Файлы", false, &theme);
    fb.render(files, buf);

    let ib = block("Коммит", false, &theme);
    let inner = ib.inner(info);
    ib.render(info, buf);
    details::render(buf, inner, app.details.as_ref(), &theme);

    let busy = app.busy();
    status_line::render(buf, status, &app.status, &hints(app), busy, &theme);
}

fn centered(buf: &mut ratatui::buffer::Buffer, area: Rect, text: &str) {
    if area.height == 0 {
        return;
    }
    let y = area.y + area.height / 2;
    Paragraph::new(text)
        .alignment(Alignment::Center)
        .render(Rect::new(area.x, y, area.width, 1), buf);
}
