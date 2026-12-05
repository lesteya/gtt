//! Дифф одного файла для сплит-вью: обе версии целиком и выравнивание строк.

pub mod align;

use anyhow::Result;

use crate::git::Git;
use crate::git::blob::{self, Content, Source};
use align::{Aligned, Text};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRequest {
    pub path: String,
    pub old_path: Option<String>,
    pub old: Source,
    pub new: Source,
    pub old_label: String,
    pub new_label: String,
    pub submodule: bool,
}

/// Сторона сплита.
#[derive(Debug, Clone)]
pub struct Side {
    pub label: String,
    pub source: Source,
    pub content: Content,
    pub text: Text,
}

#[derive(Debug, Clone)]
pub struct FileDiff {
    pub req: DiffRequest,
    pub old: Side,
    pub new: Side,
    pub aligned: Aligned,
}

impl FileDiff {
    /// Причина, по которой содержимое не показывается.
    pub fn placeholder(&self) -> Option<String> {
        if self.req.submodule {
            return Some("Подмодуль".to_owned());
        }
        for side in [&self.old, &self.new] {
            match side.content {
                Content::Binary => return Some("Бинарный файл".to_owned()),
                Content::TooLarge(n) => {
                    return Some(format!(
                        "Файл больше 2 МБ ({:.1} МБ) — не показывается",
                        n as f64 / 1024.0 / 1024.0
                    ));
                }
                _ => {}
            }
        }
        None
    }
}

fn side(git: &Git, label: String, source: Source, submodule: bool) -> Result<Side> {
    let content = if submodule {
        Content::Missing
    } else {
        blob::read(git, &source)?
    };
    let text = match &content {
        Content::Text(t) => Text::new(t.clone()),
        _ => Text::default(),
    };
    Ok(Side {
        label,
        source,
        content,
        text,
    })
}

pub fn load(git: &Git, req: DiffRequest) -> Result<FileDiff> {
    let old = side(git, req.old_label.clone(), req.old.clone(), req.submodule)?;
    let new = side(git, req.new_label.clone(), req.new.clone(), req.submodule)?;
    let aligned = align::align(&old.text, &new.text, align::TIMEOUT);
    Ok(FileDiff {
        req,
        old,
        new,
        aligned,
    })
}
