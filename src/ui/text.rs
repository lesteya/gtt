//! Подготовка текста к выводу: управляющие символы, табуляция, обрезка по ширине.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Заменяет управляющие символы видимыми и разворачивает табуляцию (шаг 4).
pub fn sanitize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut col = 0usize;
    for ch in s.chars() {
        match ch {
            '\t' => {
                let n = 4 - col % 4;
                out.extend(std::iter::repeat_n(' ', n));
                col += n;
            }
            '\r' | '\n' => {}
            c if (c as u32) < 0x20 => {
                out.push(char::from_u32(0x2400 + c as u32).unwrap_or('?'));
                col += 1;
            }
            '\u{7f}' => {
                out.push('␡');
                col += 1;
            }
            c if c.is_control() => {
                out.push('�');
                col += 1;
            }
            c => {
                out.push(c);
                col += c.width().unwrap_or(0);
            }
        }
    }
    out
}

pub fn width(s: &str) -> usize {
    s.width()
}

/// Обрезает строку до `max` колонок, ставя `…` в конце при обрезке.
pub fn truncate(s: &str, max: usize) -> String {
    if s.width() <= max {
        return s.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut w = 0;
    for ch in s.chars() {
        let cw = ch.width().unwrap_or(0);
        if w + cw > max - 1 {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_and_truncate() {
        assert_eq!(sanitize("a\tb\x01c\x7f"), "a   b␁c␡");
        assert_eq!(sanitize("ab\tc"), "ab  c");
        assert_eq!(truncate("привет мир", 7), "привет…");
        assert_eq!(truncate("abc", 3), "abc");
        assert_eq!(truncate("日本語", 4), "日…");
        assert_eq!(truncate("abc", 0), "");
    }
}
