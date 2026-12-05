//! Подсветка слоями: базовый слой syntect, поверх можно наложить другие
//! (например, семантические токены LSP). Слой — набор спанов на каждую строку.

pub mod syntect;

use std::ops::Range;

use ratatui::style::Style;

/// Спаны строки: отсортированные непересекающиеся диапазоны байтов и стили.
pub type LineSpans = Vec<(Range<usize>, Style)>;

/// Строки длиннее этого не подсвечиваются.
pub const MAX_LINE: usize = 4096;

/// Ключ кэша подсветки: содержимое (id блоба или хеш текста) и путь (от него зависит синтаксис).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub content: String,
    pub path: String,
}

impl Key {
    pub fn for_side(source: &crate::git::blob::Source, text: &str, path: &str) -> Key {
        use std::hash::{Hash, Hasher};
        let content = match source {
            crate::git::blob::Source::Blob(id) => id.clone(),
            _ => {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                text.hash(&mut h);
                format!("text:{:016x}", h.finish())
            }
        };
        Key {
            content,
            path: path.to_owned(),
        }
    }
}

/// Накладывает `top` на `base`: в пересечениях стиль `top` дополняет стиль `base`
/// (`Style::patch`), вне `top` остаётся `base`.
pub fn compose(base: &LineSpans, top: &LineSpans) -> LineSpans {
    let mut cuts: Vec<usize> = base
        .iter()
        .chain(top.iter())
        .flat_map(|(r, _)| [r.start, r.end])
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    let style_at = |spans: &LineSpans, pos: usize| {
        spans
            .binary_search_by(|(r, _)| {
                if r.end <= pos {
                    std::cmp::Ordering::Less
                } else if r.start > pos {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .ok()
            .map(|i| spans[i].1)
    };
    let mut out: LineSpans = Vec::new();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let style = match (style_at(base, a), style_at(top, a)) {
            (None, None) => continue,
            (Some(s), None) | (None, Some(s)) => s,
            (Some(s), Some(t)) => s.patch(t),
        };
        match out.last_mut() {
            Some((r, s)) if r.end == a && *s == style => r.end = b,
            _ => out.push((a..b, style)),
        }
    }
    out
}

/// Композиция слоёв по строкам: первый — базовый, остальные накладываются по порядку.
pub fn compose_layers(layers: &[&[LineSpans]]) -> Vec<LineSpans> {
    let Some((base, rest)) = layers.split_first() else {
        return Vec::new();
    };
    let mut out: Vec<LineSpans> = base.to_vec();
    for layer in rest {
        for (i, spans) in layer.iter().enumerate() {
            if i >= out.len() {
                out.resize(i + 1, Vec::new());
            }
            out[i] = compose(&out[i], spans);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::{Color, Modifier};

    #[test]
    fn overlay_patches_base() {
        let red = Style::new().fg(Color::Red);
        let bold_blue = Style::new().fg(Color::Blue).add_modifier(Modifier::BOLD);
        let base: LineSpans = vec![(0..4, red), (4..10, Style::new().fg(Color::Green))];
        let top: LineSpans = vec![(2..6, bold_blue), (12..14, bold_blue)];
        let out = compose(&base, &top);
        assert_eq!(
            out,
            vec![
                (0..2, red),
                (2..6, red.patch(bold_blue)),
                (6..10, Style::new().fg(Color::Green)),
                (12..14, bold_blue),
            ]
        );
        assert_eq!(compose(&base, &Vec::new()), base);
        let layers = compose_layers(&[std::slice::from_ref(&base), &[Vec::new(), top.clone()]]);
        assert_eq!(layers, vec![base, top]);
    }
}
