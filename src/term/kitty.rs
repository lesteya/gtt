//! Kitty graphics через Unicode-плейсхолдеры: картинка строки графа передаётся
//! один раз, а в буфер ratatui пишутся обычные ячейки с `U+10EEEE`.

use std::fmt::Write as _;
use std::num::NonZeroUsize;
use std::sync::OnceLock;

use base64::Engine as _;
use lru::LruCache;
use ratatui::style::Color;

use crate::graph::layout::RowKey;
use crate::graph::palette::Palette;
use crate::graph::raster::{self, CellSize, Geometry};

pub const PLACEHOLDER: char = '\u{10EEEE}';
const CHUNK: usize = 4096;
/// Идентификаторы картинок кодируются цветом текста: 24 бита.
const ID_LIMIT: u32 = 1 << 24;

/// Диакритики для номеров строк и колонок (из kitty `gen/rowcolumn-diacritics.txt`).
pub fn diacritics() -> &'static [char] {
    static TABLE: OnceLock<Vec<char>> = OnceLock::new();
    TABLE.get_or_init(|| {
        include_str!("rowcolumn-diacritics.txt")
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
            .filter_map(|l| l.split(';').next())
            .filter_map(|hex| u32::from_str_radix(hex, 16).ok())
            .filter_map(char::from_u32)
            .collect()
    })
}

/// Наибольшая ширина картинки в клетках, которую можно адресовать диакритиками.
pub fn max_cols() -> u16 {
    diacritics().len() as u16
}

/// Символ ячейки-плейсхолдера: строка 0, колонка `col`.
pub fn placeholder(col: u16) -> String {
    let d = diacritics();
    let mut s = String::with_capacity(12);
    s.push(PLACEHOLDER);
    s.push(d[0]);
    s.push(d[col as usize]);
    s
}

/// Цвет текста, кодирующий идентификатор картинки.
pub fn id_color(id: u32) -> Color {
    Color::Rgb((id >> 16) as u8, (id >> 8) as u8, id as u8)
}

/// Передача PNG с созданием виртуального размещения `cols × 1` клеток.
pub fn transmit(id: u32, cols: u16, png: &[u8]) -> Vec<u8> {
    let data = base64::engine::general_purpose::STANDARD.encode(png);
    let chunks: Vec<&[u8]> = data.as_bytes().chunks(CHUNK).collect();
    let mut out = Vec::with_capacity(data.len() + 64 * chunks.len());
    for (i, chunk) in chunks.iter().enumerate() {
        let more = u8::from(i + 1 < chunks.len());
        if i == 0 {
            write!(
                Fmt(&mut out),
                "\x1b_Gq=2,a=T,U=1,C=1,f=100,i={id},c={cols},r=1,m={more};"
            )
            .unwrap();
        } else {
            write!(Fmt(&mut out), "\x1b_Gq=2,m={more};").unwrap();
        }
        out.extend_from_slice(chunk);
        out.extend_from_slice(b"\x1b\\");
    }
    out
}

/// Удаление картинки вместе с данными.
pub fn delete(id: u32) -> Vec<u8> {
    format!("\x1b_Gq=2,a=d,d=I,i={id}\x1b\\").into_bytes()
}

struct Fmt<'a>(&'a mut Vec<u8>);

impl std::fmt::Write for Fmt<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Image {
    pub id: u32,
    pub cols: u16,
}

/// Кэш переданных картинок строк. Байты передачи и удаления копятся в `pending`
/// и пишутся в терминал перед кадром.
pub struct ImageCache {
    lru: LruCache<(CellSize, RowKey), Image>,
    next_id: u32,
    pending: Vec<u8>,
    pub geo: Geometry,
    pub palette: Palette,
}

impl ImageCache {
    pub fn new(cell: CellSize, palette: Palette, capacity: usize, first_id: u32) -> ImageCache {
        ImageCache {
            lru: LruCache::new(NonZeroUsize::new(capacity.max(1)).unwrap()),
            next_id: first_id.clamp(1, ID_LIMIT - 1),
            pending: Vec::new(),
            geo: Geometry::new(cell),
            palette,
        }
    }

    /// Случайный начальный id, чтобы не пересечься с другими программами в терминале.
    pub fn random_first_id() -> u32 {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let x = t ^ (u64::from(std::process::id()) << 20);
        let x = x.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        ((x >> 40) as u32 % (ID_LIMIT - 1)) + 1
    }

    fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = if id + 1 >= ID_LIMIT { 1 } else { id + 1 };
        id
    }

    pub fn cell(&self) -> CellSize {
        self.geo.cell
    }

    /// Картинка строки: из кэша или новая (передача ставится в очередь).
    pub fn get(&mut self, key: &RowKey) -> Image {
        let cell = self.geo.cell;
        let k = (cell, key.clone());
        if let Some(img) = self.lru.get(&k) {
            return *img;
        }
        let cols = self.geo.cells(key).min(max_cols());
        let pm = raster::render(key, &self.geo, &self.palette);
        let png = pm.encode_png().unwrap_or_default();
        let id = self.alloc_id();
        self.pending.extend(transmit(id, cols, &png));
        let img = Image { id, cols };
        if let Some((_, old)) = self.lru.push(k, img)
            && old.id != id
        {
            self.pending.extend(delete(old.id));
        }
        img
    }

    pub fn take_pending(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.pending)
    }

    pub fn len(&self) -> usize {
        self.lru.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lru.is_empty()
    }

    /// Удаляет все картинки (в очередь) и очищает кэш.
    pub fn clear(&mut self) {
        while let Some((_, img)) = self.lru.pop_lru() {
            self.pending.extend(delete(img.id));
        }
    }

    /// Полный сброс с новым размером клетки или палитрой.
    pub fn reset(&mut self, cell: CellSize, palette: Palette) {
        self.clear();
        self.geo = Geometry::new(cell);
        self.palette = palette;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::layout::Seg;

    fn key(n: u32) -> RowKey {
        RowKey {
            node: (0, 1),
            up: vec![],
            down: vec![Seg {
                from: 0,
                to: n,
                color: 1,
            }],
        }
    }

    #[test]
    fn diacritics_table() {
        let d = diacritics();
        assert_eq!(d.len(), 297);
        assert_eq!(d[0], '\u{0305}');
        assert_eq!(d[1], '\u{030D}');
    }

    #[test]
    fn placeholder_cell() {
        let s = placeholder(2);
        let chars: Vec<char> = s.chars().collect();
        assert_eq!(chars, ['\u{10EEEE}', '\u{0305}', '\u{030E}']);
        assert_eq!(unicode_width::UnicodeWidthStr::width(s.as_str()), 1);
        assert_eq!(id_color(0x123456), Color::Rgb(0x12, 0x34, 0x56));
    }

    #[test]
    fn transmit_is_chunked() {
        let png = vec![7u8; 10_000];
        let out = String::from_utf8(transmit(42, 3, &png)).unwrap();
        let parts: Vec<&str> = out.split("\x1b\\").filter(|p| !p.is_empty()).collect();
        let b64_len = 10_000usize.div_ceil(3) * 4;
        assert_eq!(parts.len(), b64_len.div_ceil(CHUNK));
        assert!(parts[0].starts_with("\x1b_Gq=2,a=T,U=1,C=1,f=100,i=42,c=3,r=1,m=1;"));
        assert!(parts[1].starts_with("\x1b_Gq=2,m=1;"));
        assert!(parts.last().unwrap().starts_with("\x1b_Gq=2,m=0;"));
        let mut data = String::new();
        for p in &parts {
            let (_, payload) = p.split_once(';').unwrap();
            assert!(payload.len() <= CHUNK);
            data.push_str(payload);
        }
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(data)
            .unwrap();
        assert_eq!(decoded, png);
        let single = String::from_utf8(transmit(5, 1, b"x")).unwrap();
        assert!(single.contains(",m=0;"));
        assert_eq!(single.matches("\x1b_G").count(), 1);
    }

    #[test]
    fn cache_reuses_and_evicts() {
        let cell = CellSize { w: 8, h: 16 };
        let mut c = ImageCache::new(cell, Palette::dark(), 2, 100);
        let a = c.get(&key(0));
        let pending = String::from_utf8(c.take_pending()).unwrap();
        assert!(pending.contains("i=100,"));
        assert_eq!(c.get(&key(0)), a);
        assert!(c.take_pending().is_empty());
        let b = c.get(&key(1));
        assert_eq!(b.id, 101);
        c.take_pending();
        c.get(&key(0));
        // key(1) — самый старый, вытесняется.
        let d = c.get(&key(2));
        assert_eq!(d.id, 102);
        let pending = String::from_utf8(c.take_pending()).unwrap();
        assert!(pending.contains("a=d,d=I,i=101\x1b\\"));
        assert_eq!(c.len(), 2);
        c.clear();
        let pending = String::from_utf8(c.take_pending()).unwrap();
        assert!(pending.contains("i=100\x1b\\") && pending.contains("i=102\x1b\\"));
        assert!(c.is_empty());
    }

    #[test]
    fn ids_wrap_within_24_bits() {
        let mut c = ImageCache::new(CellSize { w: 8, h: 16 }, Palette::dark(), 4, ID_LIMIT - 1);
        assert_eq!(c.get(&key(0)).id, ID_LIMIT - 1);
        assert_eq!(c.get(&key(1)).id, 1);
        let r = ImageCache::random_first_id();
        assert!((1..ID_LIMIT).contains(&r));
    }
}
