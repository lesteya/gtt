//! Раскладка графа по схеме IntelliJ: layout index через DFS от голов веток,
//! элементы строки сортируются по нему и уплотняются без дыр.

/// Отрезок ребра между строкой `r` и `r + 1`: из позиции `from` в строке `r`
/// в позицию `to` в строке `r + 1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Seg {
    pub from: u32,
    pub to: u32,
    /// Ключ цвета: layout index цепочки, к которой относится ребро.
    pub color: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowLayout {
    pub node_pos: u32,
    /// Ключ цвета узла: его layout index.
    pub node_color: u32,
    /// Число элементов (узел и проходящие рёбра) в строке.
    pub width: u32,
    /// Отрезки к следующей строке, отсортированы по `(from, to)`.
    pub down: Vec<Seg>,
}

#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub rows: Vec<RowLayout>,
}

impl Layout {
    /// Отрезки, приходящие в строку `r` сверху.
    pub fn up(&self, r: usize) -> &[Seg] {
        if r == 0 { &[] } else { &self.rows[r - 1].down }
    }

    /// Число дорожек, которые задевает отрисовка строки (с учётом диагоналей к соседям).
    pub fn lanes(&self, r: usize) -> u32 {
        let row = &self.rows[r];
        let up = self.up(r).iter().map(|s| s.from.max(s.to) + 1);
        let down = row.down.iter().map(|s| s.from.max(s.to) + 1);
        up.chain(down).fold(row.width, u32::max)
    }

    /// Ключ кэша картинки строки: всё, от чего зависит её вид.
    pub fn row_key(&self, r: usize) -> RowKey {
        let row = &self.rows[r];
        RowKey {
            node: (row.node_pos, row.node_color),
            up: self.up(r).to_vec(),
            down: row.down.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RowKey {
    pub node: (u32, u32),
    pub up: Vec<Seg>,
    pub down: Vec<Seg>,
}

/// Ключ сортировки элемента строки. Полный порядок, не зависит от строки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Elem {
    k: u32,
    class: u8,
    other: u32,
    u: u32,
    d: u32,
}

impl Elem {
    fn is_node(&self) -> bool {
        self.u == self.d
    }
}

struct Chains {
    li: Vec<u32>,
    next: Vec<u32>,
}

const NONE: u32 = u32::MAX;

/// Layout index: итеративный DFS из голов по порядку приоритета.
fn chains<'a>(
    n: usize,
    parents: &impl Fn(usize) -> &'a [usize],
    rank: &impl Fn(usize) -> u8,
) -> Chains {
    let mut has_child = vec![false; n];
    for r in 0..n {
        for &p in parents(r) {
            if p > r && p < n {
                has_child[p] = true;
            }
        }
    }
    let mut heads: Vec<usize> = (0..n).filter(|&r| !has_child[r]).collect();
    heads.sort_by_key(|&r| (rank(r), r));

    let mut li = vec![0u32; n];
    let mut next = vec![NONE; n];
    let mut next_li = 1u32;
    let mut stack: Vec<usize> = Vec::new();
    for h in heads {
        if li[h] != 0 {
            continue;
        }
        li[h] = next_li;
        let mut cur = next_li;
        next_li += 1;
        stack.push(h);
        let mut fresh = false;
        while let Some(&top) = stack.last() {
            let unvisited = parents(top)
                .iter()
                .copied()
                .find(|&p| p > top && p < n && li[p] == 0);
            match unvisited {
                Some(p) => {
                    if fresh {
                        cur = next_li;
                        next_li += 1;
                        fresh = false;
                    } else {
                        next[top] = p as u32;
                    }
                    li[p] = cur;
                    stack.push(p);
                }
                None => {
                    stack.pop();
                    fresh = true;
                }
            }
        }
    }
    Chains { li, next }
}

impl Chains {
    fn node(&self, r: usize) -> Elem {
        Elem {
            k: self.li[r],
            class: 1,
            other: 0,
            u: r as u32,
            d: r as u32,
        }
    }

    fn edge(&self, u: usize, d: usize) -> Elem {
        let (a, b) = (self.li[u], self.li[d]);
        let (k, class, other) = if a != b {
            (a.max(b), 0, a.min(b))
        } else if self.next[u] == d as u32 {
            (a, 1, 0)
        } else {
            (a, 2, 0)
        };
        Elem {
            k,
            class,
            other,
            u: u as u32,
            d: d as u32,
        }
    }
}

fn find(row: &[Elem], e: &Elem) -> u32 {
    row.binary_search(e).expect("элемент есть в строке") as u32
}

/// Считает раскладку. `parents(r)` — строки родителей коммита `r` (больше `r`),
/// `rank(r)` — приоритет головы ветки (меньше — левее).
pub fn layout<'a>(
    n: usize,
    parents: impl Fn(usize) -> &'a [usize],
    rank: impl Fn(usize) -> u8,
) -> Layout {
    layout_traced(n, &parents, &rank, |_, _, _| {})
}

/// Как [`layout`], но сообщает, какому ребру `(u, d)` принадлежит каждый отрезок.
fn layout_traced<'a>(
    n: usize,
    parents: &impl Fn(usize) -> &'a [usize],
    rank: &impl Fn(usize) -> u8,
    mut trace: impl FnMut(usize, Seg, (usize, usize)),
) -> Layout {
    let ch = chains(n, parents, rank);
    let valid = |r: usize| {
        let ps = parents(r);
        ps.iter()
            .enumerate()
            .filter(move |&(i, &p)| p > r && p < n && !ps[..i].contains(&p))
            .map(|(_, &p)| p)
    };
    let mut rows = Vec::with_capacity(n);
    let mut cur: Vec<Elem> = if n > 0 { vec![ch.node(0)] } else { Vec::new() };
    for r in 0..n {
        let node = ch.node(r);
        let node_pos = find(&cur, &node);
        let mut row = RowLayout {
            node_pos,
            node_color: node.k,
            width: cur.len() as u32,
            down: Vec::new(),
        };
        if r + 1 < n {
            let mut next: Vec<Elem> = cur
                .iter()
                .copied()
                .filter(|e| !e.is_node() && e.d as usize != r + 1)
                .collect();
            next.extend(valid(r).filter(|&d| d > r + 1).map(|d| ch.edge(r, d)));
            next.push(ch.node(r + 1));
            next.sort_unstable();
            let next_node = find(&next, &ch.node(r + 1));
            let to = |e: &Elem| {
                if e.d as usize == r + 1 {
                    next_node
                } else {
                    find(&next, e)
                }
            };
            for (i, e) in cur.iter().enumerate().filter(|(_, e)| !e.is_node()) {
                let seg = Seg {
                    from: i as u32,
                    to: to(e),
                    color: e.k,
                };
                trace(r, seg, (e.u as usize, e.d as usize));
                row.down.push(seg);
            }
            for d in valid(r) {
                let e = ch.edge(r, d);
                let seg = Seg {
                    from: node_pos,
                    to: to(&e),
                    color: e.k,
                };
                trace(r, seg, (r, d));
                row.down.push(seg);
            }
            row.down.sort_unstable();
            cur = next;
        }
        rows.push(row);
    }
    Layout { rows }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    fn random_dag(rng: &mut Rng, n: usize) -> Vec<Vec<usize>> {
        (0..n)
            .map(|r| {
                let left = n - r - 1;
                if left == 0 {
                    return Vec::new();
                }
                let count = match rng.below(10) {
                    0 => 0,
                    1..=6 => 1,
                    7 | 8 => 2,
                    _ => 3,
                };
                (0..count)
                    .map(|i| {
                        let span = if i == 0 { 3.min(left) } else { left };
                        r + 1 + rng.below(span)
                    })
                    .collect()
            })
            .collect()
    }

    fn check_invariants(parents: &[Vec<usize>], ranks: &[u8]) {
        let n = parents.len();
        let mut by_edge: HashMap<(usize, usize), Vec<(usize, Seg)>> = HashMap::new();
        let layout = layout_traced(n, &|r| parents[r].as_slice(), &|r| ranks[r], |r, s, e| {
            by_edge.entry(e).or_default().push((r, s))
        });
        assert_eq!(layout.rows.len(), n);
        for r in 0..n {
            let row = &layout.rows[r];
            assert!(row.node_pos < row.width);
            // Плотность и уникальность: каждая позиция занята ровно одним элементом.
            let ins: Vec<u32> = layout
                .up(r)
                .iter()
                .map(|s| s.to)
                .filter(|&p| p != row.node_pos)
                .collect();
            let outs: Vec<u32> = row
                .down
                .iter()
                .map(|s| s.from)
                .filter(|&p| p != row.node_pos)
                .collect();
            let ins_set: HashSet<u32> = ins.iter().copied().collect();
            assert_eq!(
                ins_set.len(),
                ins.len(),
                "строка {r}: позиции входов не уникальны"
            );
            let outs_set: HashSet<u32> = outs.iter().copied().collect();
            assert_eq!(
                outs_set.len(),
                outs.len(),
                "строка {r}: позиции выходов не уникальны"
            );
            assert_eq!(
                ins_set, outs_set,
                "строка {r}: проходящие рёбра не непрерывны"
            );
            let mut all = ins_set.clone();
            all.insert(row.node_pos);
            assert_eq!(all.len() as u32, row.width, "строка {r}: есть дыры");
            assert!(all.iter().all(|&p| p < row.width));
            for s in &row.down {
                assert!(s.from < row.width);
                assert!(s.to < layout.rows[r + 1].width);
            }
        }
        // Каждое ребро непрерывно от u до d.
        for (u, ps) in parents.iter().enumerate() {
            let mut seen = HashSet::new();
            for &d in ps {
                if !seen.insert(d) {
                    continue;
                }
                let segs = &by_edge[&(u, d)];
                assert_eq!(segs.len(), d - u, "ребро {u}->{d}");
                for (i, (r, s)) in segs.iter().enumerate() {
                    assert_eq!(*r, u + i);
                    if i == 0 {
                        assert_eq!(s.from, layout.rows[u].node_pos);
                    } else {
                        assert_eq!(s.from, segs[i - 1].1.to);
                    }
                    if *r + 1 == d {
                        assert_eq!(s.to, layout.rows[d].node_pos);
                    }
                }
            }
        }
    }

    #[test]
    fn random_dags_keep_invariants() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for case in 0..300 {
            let n = 1 + rng.below(if case < 200 { 30 } else { 200 });
            let parents = random_dag(&mut rng, n);
            let ranks: Vec<u8> = (0..n).map(|_| rng.below(7) as u8).collect();
            check_invariants(&parents, &ranks);
        }
    }

    #[test]
    fn main_chain_stays_leftmost() {
        // 0: feature tip, 1: main tip, 2: common base.
        let parents = [vec![2], vec![2], vec![]];
        let ranks = [3, 0, 6];
        let l = layout(3, |r| parents[r].as_slice(), |r| ranks[r]);
        // В строке 0 других элементов нет, узел ветки стоит на позиции 0;
        // в строке 1 main левее ребра ветки.
        assert_eq!(l.rows[0].node_pos, 0);
        assert_eq!(l.rows[1].node_pos, 0);
        assert_eq!(l.rows[1].width, 2);
        assert_eq!(
            l.rows[0].down,
            vec![Seg {
                from: 0,
                to: 1,
                color: 2
            }]
        );
        assert_eq!(l.rows[2].node_pos, 0);
        assert_eq!(l.rows[1].node_color, l.rows[2].node_color);
    }

    #[test]
    fn empty_and_single() {
        assert!(layout(0, |_| &[], |_| 0).rows.is_empty());
        let l = layout(1, |_| &[], |_| 0);
        assert_eq!(l.rows[0].width, 1);
        assert!(l.rows[0].down.is_empty());
    }
}
