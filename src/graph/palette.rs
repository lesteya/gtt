//! Палитра веток: ключ цвета (layout index) → RGB и ближайший цвет из 256-цветной палитры.

const DARK: [[u8; 3]; 12] = [
    [0x61, 0xaf, 0xef],
    [0x98, 0xc3, 0x79],
    [0xe0, 0x6c, 0x75],
    [0xc6, 0x78, 0xdd],
    [0xe5, 0xc0, 0x7b],
    [0x56, 0xb6, 0xc2],
    [0xd1, 0x9a, 0x66],
    [0xf0, 0x71, 0xc4],
    [0x7e, 0xd3, 0xa0],
    [0xab, 0xb2, 0xff],
    [0xff, 0x91, 0x5a],
    [0xa0, 0xc8, 0x46],
];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Palette {
    colors: Vec<[u8; 3]>,
}

impl Default for Palette {
    fn default() -> Self {
        Palette::dark()
    }
}

impl Palette {
    pub fn dark() -> Palette {
        Palette {
            colors: DARK.to_vec(),
        }
    }

    /// Для светлого фона: те же оттенки, затемнённые для контраста.
    pub fn light() -> Palette {
        Palette {
            colors: DARK
                .iter()
                .map(|c| c.map(|v| (v as u32 * 62 / 100) as u8))
                .collect(),
        }
    }

    pub fn for_background(bg: [u8; 3]) -> Palette {
        if is_light(bg) {
            Palette::light()
        } else {
            Palette::dark()
        }
    }

    pub fn len(&self) -> usize {
        self.colors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.colors.is_empty()
    }

    /// Цвет по ключу (layout index начинается с 1).
    pub fn rgb(&self, key: u32) -> [u8; 3] {
        self.colors[(key.max(1) - 1) as usize % self.colors.len()]
    }

    /// Ближайший цвет 256-цветной палитры (куб 6×6×6).
    pub fn ansi256(&self, key: u32) -> u8 {
        let level = |v: u8| -> u8 {
            const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
            (0..6)
                .min_by_key(|&i| (LEVELS[i] as i32 - v as i32).abs())
                .unwrap() as u8
        };
        let [r, g, b] = self.rgb(key);
        16 + 36 * level(r) + 6 * level(g) + level(b)
    }
}

/// Относительная яркость по Rec. 709.
pub fn is_light(bg: [u8; 3]) -> bool {
    let [r, g, b] = bg.map(|v| v as f32 / 255.0);
    0.2126 * r + 0.7152 * g + 0.0722 * b > 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_cycle_and_start_at_one() {
        let p = Palette::dark();
        assert_eq!(p.rgb(1), DARK[0]);
        assert_eq!(p.rgb(0), DARK[0]);
        assert_eq!(p.rgb(13), DARK[0]);
        assert_eq!(p.rgb(2), DARK[1]);
        assert_eq!(p.ansi256(1), 16 + 36 + 6 * 3 + 5);
        assert!(is_light([0xff, 0xff, 0xff]));
        assert!(!is_light([0x28, 0x2c, 0x34]));
    }
}
