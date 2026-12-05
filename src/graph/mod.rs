//! Граф коммитов: раскладка и рендер (символьный и пиксельный).

pub mod layout;
pub mod palette;
pub mod raster;
pub mod text;

use crate::git::log::Log;
use crate::git::refs::Refs;

pub use layout::{Layout, RowKey, RowLayout, Seg};

/// Раскладка графа для загруженного лога.
pub fn build(log: &Log, refs: &Refs) -> Layout {
    let ranks: Vec<u8> = log.commits.iter().map(|c| refs.rank(&c.id)).collect();
    layout::layout(log.len(), |r| &log.commits[r].parents, |r| ranks[r])
}
