//! Базовый слой подсветки: syntect с грамматиками bat (two-face).

use std::sync::OnceLock;

use ratatui::style::{Color, Modifier, Style};
use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, Theme};
use syntect::parsing::{SyntaxReference, SyntaxSet};
use two_face::theme::EmbeddedThemeName;

use super::{LineSpans, MAX_LINE};
use crate::diff::align::Text;

pub fn syntaxes() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(two_face::syntax::extra_newlines)
}

pub fn theme(light: bool) -> &'static Theme {
    static DARK: OnceLock<Theme> = OnceLock::new();
    static LIGHT: OnceLock<Theme> = OnceLock::new();
    let (cell, name) = if light {
        (&LIGHT, EmbeddedThemeName::OneHalfLight)
    } else {
        (&DARK, EmbeddedThemeName::OneHalfDark)
    };
    cell.get_or_init(|| two_face::theme::extra().get(name).clone())
}

/// Синтаксис по имени файла, расширению или первой строке.
pub fn find(path: &str, first_line: &str) -> Option<&'static SyntaxReference> {
    let ss = syntaxes();
    let name = path.rsplit('/').next().unwrap_or(path);
    ss.find_syntax_by_extension(name)
        .or_else(|| {
            name.rsplit_once('.')
                .and_then(|(_, ext)| ss.find_syntax_by_extension(ext))
        })
        .or_else(|| {
            name.rsplit_once('.')
                .and_then(|(_, ext)| ss.find_syntax_by_extension(&ext.to_lowercase()))
        })
        .or_else(|| ss.find_syntax_by_first_line(first_line))
        .filter(|s| s.name != "Plain Text")
}

fn style(s: syntect::highlighting::Style) -> Style {
    let mut st = Style::new().fg(Color::Rgb(s.foreground.r, s.foreground.g, s.foreground.b));
    if s.font_style.contains(FontStyle::BOLD) {
        st = st.add_modifier(Modifier::BOLD);
    }
    if s.font_style.contains(FontStyle::ITALIC) {
        st = st.add_modifier(Modifier::ITALIC);
    }
    if s.font_style.contains(FontStyle::UNDERLINE) {
        st = st.add_modifier(Modifier::UNDERLINED);
    }
    st
}

/// Подсветка всего файла построчно с переносом состояния парсера между строками.
/// `stop` проверяется периодически: `true` — прервать (появился более новый запрос).
pub fn highlight(
    text: &Text,
    path: &str,
    light: bool,
    stop: &dyn Fn() -> bool,
) -> Option<Vec<LineSpans>> {
    let first = if text.is_empty() {
        ""
    } else {
        text.line_with_eol(0)
    };
    let syntax = find(path, first)?;
    let mut h = HighlightLines::new(syntax, theme(light));
    let ss = syntaxes();
    let mut out = Vec::with_capacity(text.len());
    for i in 0..text.len() {
        if i % 256 == 0 && stop() {
            return None;
        }
        let line = text.line_with_eol(i);
        let visible = text.line(i).len();
        if line.len() > MAX_LINE {
            out.push(Vec::new());
            continue;
        }
        let Ok(regions) = h.highlight_line(line, ss) else {
            out.push(Vec::new());
            continue;
        };
        let mut spans: LineSpans = Vec::with_capacity(regions.len());
        let mut pos = 0;
        for (st, piece) in regions {
            let end = (pos + piece.len()).min(visible);
            if end > pos {
                let s = style(st);
                match spans.last_mut() {
                    Some((r, prev)) if *prev == s && r.end == pos => r.end = end,
                    _ => spans.push((pos..end, s)),
                }
            }
            pos += piece.len();
        }
        out.push(spans);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(path: &str, first: &str) -> Option<&'static str> {
        find(path, first).map(|s| s.name.as_str())
    }

    #[test]
    fn syntax_by_name_extension_and_first_line() {
        assert_eq!(name("src/main.rs", ""), Some("Rust"));
        assert_eq!(name("Makefile", ""), Some("Makefile"));
        assert_eq!(name("a/b/Dockerfile", ""), Some("Dockerfile"));
        assert_eq!(name("x.PY", ""), Some("Python"));
        assert_eq!(name("bin/tool", "#!/usr/bin/env python3\n"), Some("Python"));
        assert_eq!(
            name("run", "#!/bin/bash\n"),
            Some("Bourne Again Shell (bash)")
        );
        assert_eq!(name("notes.unknownext", "hello\n"), None);
        assert!(name("Cargo.toml", "").is_some());
        assert!(name("app.tsx", "").is_some());
    }

    #[test]
    fn spans_cover_lines_without_holes() {
        let text = Text::new("fn main() {\n    let x = \"строка\"; // коммент\n}\r\n".into());
        let hl = highlight(&text, "a.rs", false, &|| false).unwrap();
        assert_eq!(hl.len(), 3);
        for (i, spans) in hl.iter().enumerate() {
            let mut pos = 0;
            for (r, _) in spans {
                assert_eq!(r.start, pos, "строка {i}: дыра");
                assert!(r.end > r.start);
                pos = r.end;
            }
            assert_eq!(pos, text.line(i).len(), "строка {i}: не до конца");
        }
    }

    #[test]
    fn state_carries_across_lines() {
        let text =
            Text::new("let a = 1; /* начало\nвнутри комментария\nконец */ let b = 2;\n".into());
        let hl = highlight(&text, "a.rs", false, &|| false).unwrap();
        let comment = hl[0].last().unwrap().1;
        // Вторая строка целиком внутри многострочного комментария.
        assert_eq!(hl[1].len(), 1);
        assert_eq!(hl[1][0].1.fg, comment.fg);
        // А в начале первой — не комментарий.
        assert_ne!(hl[0][0].1.fg, comment.fg);
    }

    #[test]
    fn overlay_layer_on_top_of_syntect() {
        let text = Text::new("let value = 1;\n".into());
        let base = highlight(&text, "a.rs", false, &|| false).unwrap();
        let mark = Style::new()
            .fg(Color::Magenta)
            .add_modifier(Modifier::UNDERLINED);
        let layer: Vec<LineSpans> = vec![vec![(4..9, mark)]];
        let out = crate::highlight::compose_layers(&[&base, &layer]);
        let at = |pos: usize| out[0].iter().find(|(r, _)| r.contains(&pos)).unwrap().1;
        assert_eq!(at(5).fg, Some(Color::Magenta));
        assert!(at(5).add_modifier.contains(Modifier::UNDERLINED));
        assert_eq!(
            at(0),
            base[0].iter().find(|(r, _)| r.contains(&0)).unwrap().1
        );
        let end: usize = out[0].last().unwrap().0.end;
        assert_eq!(end, text.line(0).len());
    }

    #[test]
    fn stop_interrupts_and_long_lines_are_skipped() {
        let text = Text::new(format!("let a = 1;\n{}\n", "x".repeat(MAX_LINE + 1)));
        assert!(highlight(&text, "a.rs", false, &|| true).is_none());
        let hl = highlight(&text, "a.rs", true, &|| false).unwrap();
        assert!(!hl[0].is_empty());
        assert!(hl[1].is_empty());
    }
}
