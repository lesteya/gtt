//! Выравнивание строк двух версий файла для сплит-вью (similar, Histogram, таймаут).

use std::time::{Duration, Instant};

use similar::{Algorithm, DiffOp};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Equal,
    /// Строка только слева.
    Delete,
    /// Строка только справа.
    Insert,
    /// Строки с обеих сторон, но разные.
    Modify,
}

/// Строка сплита: номера строк (с нуля) старой и новой версии.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub kind: Kind,
    pub old: Option<u32>,
    pub new: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Aligned {
    pub rows: Vec<Row>,
    /// Строки сплита, с которых начинаются блоки изменений.
    pub hunks: Vec<usize>,
}

/// Текст, разбитый на строки (без `\n`; `\r` остаётся в строке).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Text {
    pub text: String,
    ranges: Vec<(usize, usize)>,
    /// Последняя строка заканчивается переводом строки.
    pub final_eol: bool,
}

impl Text {
    pub fn new(text: String) -> Text {
        let mut ranges = Vec::new();
        let mut start = 0;
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                ranges.push((start, i));
                start = i + 1;
            }
        }
        let final_eol = start == text.len();
        if !final_eol {
            ranges.push((start, text.len()));
        }
        let final_eol = final_eol && !ranges.is_empty();
        Text {
            text,
            ranges,
            final_eol,
        }
    }

    pub fn len(&self) -> usize {
        self.ranges.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    pub fn line(&self, i: usize) -> &str {
        let (a, b) = self.ranges[i];
        &self.text[a..b]
    }

    /// Строка с переводом строки, если он есть (для подсветки).
    pub fn line_with_eol(&self, i: usize) -> &str {
        let (a, b) = self.ranges[i];
        let end = if b < self.text.len() { b + 1 } else { b };
        &self.text[a..end]
    }

    fn tokens(&self) -> Vec<(&str, bool)> {
        (0..self.len())
            .map(|i| (self.line(i), i + 1 < self.len() || self.final_eol))
            .collect()
    }
}

pub const TIMEOUT: Duration = Duration::from_millis(500);

pub fn align(old: &Text, new: &Text, timeout: Duration) -> Aligned {
    let (a, b) = (old.tokens(), new.tokens());
    let ops = similar::capture_diff_slices_deadline(
        Algorithm::Histogram,
        &a,
        &b,
        Some(Instant::now() + timeout),
    );
    let mut out = Aligned::default();
    // Соседние удаления и вставки — один блок изменений.
    let mut del: Vec<u32> = Vec::new();
    let mut ins: Vec<u32> = Vec::new();
    let flush = |out: &mut Aligned, del: &mut Vec<u32>, ins: &mut Vec<u32>| {
        if del.is_empty() && ins.is_empty() {
            return;
        }
        out.hunks.push(out.rows.len());
        let n = del.len().max(ins.len());
        for i in 0..n {
            let (o, nw) = (del.get(i).copied(), ins.get(i).copied());
            let kind = match (o, nw) {
                (Some(_), Some(_)) => Kind::Modify,
                (Some(_), None) => Kind::Delete,
                _ => Kind::Insert,
            };
            out.rows.push(Row {
                kind,
                old: o,
                new: nw,
            });
        }
        del.clear();
        ins.clear();
    };
    for op in ops {
        match op {
            DiffOp::Equal {
                old_index,
                new_index,
                len,
            } => {
                flush(&mut out, &mut del, &mut ins);
                for k in 0..len {
                    out.rows.push(Row {
                        kind: Kind::Equal,
                        old: Some((old_index + k) as u32),
                        new: Some((new_index + k) as u32),
                    });
                }
            }
            DiffOp::Delete {
                old_index, old_len, ..
            } => del.extend((old_index..old_index + old_len).map(|i| i as u32)),
            DiffOp::Insert {
                new_index, new_len, ..
            } => ins.extend((new_index..new_index + new_len).map(|i| i as u32)),
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                del.extend((old_index..old_index + old_len).map(|i| i as u32));
                ins.extend((new_index..new_index + new_len).map(|i| i as u32));
            }
        }
    }
    flush(&mut out, &mut del, &mut ins);
    out
}

impl Aligned {
    /// Начало следующего блока изменений после `cursor`.
    pub fn next_hunk(&self, cursor: usize) -> Option<usize> {
        self.hunks.iter().copied().find(|&h| h > cursor)
    }

    /// Начало предыдущего блока (или текущего, если курсор внутри него).
    pub fn prev_hunk(&self, cursor: usize) -> Option<usize> {
        self.hunks.iter().rev().copied().find(|&h| h < cursor)
    }

    /// Строка новой версии для редактора (с единицы): под курсором, иначе ближайшая ниже,
    /// иначе ближайшая выше.
    pub fn editor_line(&self, cursor: usize) -> u32 {
        let below = self.rows.iter().skip(cursor).find_map(|r| r.new);
        let above = || {
            self.rows[..cursor.min(self.rows.len())]
                .iter()
                .rev()
                .find_map(|r| r.new)
        };
        below.or_else(above).map_or(1, |n| n + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(old: &str, new: &str) -> Vec<String> {
        let (o, n) = (Text::new(old.into()), Text::new(new.into()));
        let a = align(&o, &n, TIMEOUT);
        a.rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let side = |t: &Text, l: Option<u32>| {
                    l.map_or("~".to_owned(), |l| t.line(l as usize).to_owned())
                };
                let mark = if a.hunks.contains(&i) { "@" } else { " " };
                let k = match r.kind {
                    Kind::Equal => '=',
                    Kind::Delete => '-',
                    Kind::Insert => '+',
                    Kind::Modify => '~',
                };
                format!("{mark}{k} {} | {}", side(&o, r.old), side(&n, r.new))
            })
            .collect()
    }

    #[test]
    fn insert_delete_and_replace() {
        assert_eq!(
            show("a\nb\nc\n", "a\nx\nb\nc\n"),
            [" = a | a", "@+ ~ | x", " = b | b", " = c | c"]
        );
        assert_eq!(
            show("a\nb\nc\n", "a\nc\n"),
            [" = a | a", "@- b | ~", " = c | c"]
        );
        // Замена трёх строк двумя: две пары «изменено» и одно удаление.
        assert_eq!(
            show("a\n1\n2\n3\nz\n", "a\nX\nY\nz\n"),
            [" = a | a", "@~ 1 | X", " ~ 2 | Y", " - 3 | ~", " = z | z"]
        );
        assert_eq!(
            show("a\n1\nz\n", "a\nX\nY\nW\nz\n"),
            [" = a | a", "@~ 1 | X", " + ~ | Y", " + ~ | W", " = z | z"]
        );
    }

    #[test]
    fn empty_sides() {
        assert_eq!(show("", "a\nb\n"), ["@+ ~ | a", " + ~ | b"]);
        assert_eq!(show("a\n", ""), ["@- a | ~"]);
        assert!(show("", "").is_empty());
    }

    #[test]
    fn missing_final_newline_and_crlf() {
        // Последняя строка отличается только переводом строки.
        assert_eq!(show("a\nb\n", "a\nb"), [" = a | a", "@~ b | b"]);
        let t = Text::new("a\nb".into());
        assert!(!t.final_eol);
        assert_eq!(t.line_with_eol(0), "a\n");
        assert_eq!(t.line_with_eol(1), "b");
        assert!(Text::new("a\n".into()).final_eol);
        // CRLF против LF — изменённые строки, `\r` остаётся в тексте.
        assert_eq!(
            show("a\r\nb\r\n", "a\nb\r\n"),
            ["@~ a\r | a", " = b\r | b\r"]
        );
        assert_eq!(Text::new("\n".into()).len(), 1);
    }

    #[test]
    fn hunk_navigation_and_editor_line() {
        let (o, n) = (
            Text::new("a\nb\nc\nd\ne\nf\n".into()),
            Text::new("a\nB\nc\nd\nf\ng\n".into()),
        );
        let a = align(&o, &n, TIMEOUT);
        // ~ b|B, - e, + g
        assert_eq!(a.hunks.len(), 3);
        assert_eq!(a.next_hunk(0), Some(1));
        assert_eq!(a.next_hunk(1), Some(a.hunks[1]));
        assert_eq!(a.next_hunk(a.hunks[2]), None);
        assert_eq!(a.prev_hunk(a.hunks[2]), Some(a.hunks[1]));
        assert_eq!(a.prev_hunk(1), None);
        assert_eq!(a.prev_hunk(2), Some(1));
        // На удалённой строке — следующая строка новой версии.
        let del = a.hunks[1];
        assert_eq!(a.rows[del].new, None);
        assert_eq!(a.editor_line(del), a.rows[del + 1].new.unwrap() + 1);
        assert_eq!(a.editor_line(0), 1);
        // Удалено всё: строки новой версии нет — первая.
        let a = align(&Text::new("x\n".into()), &Text::new(String::new()), TIMEOUT);
        assert_eq!(a.editor_line(0), 1);
        // Ниже ничего нет — ближайшая выше.
        let a = align(
            &Text::new("a\nb\n".into()),
            &Text::new("a\n".into()),
            TIMEOUT,
        );
        assert_eq!(a.editor_line(1), 1);
    }
}
