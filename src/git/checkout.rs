//! Checkout с выбранного коммита: ветки, tracking-ветки, detached HEAD, новая ветка.
//! Разбор отказа из-за локальных изменений, Smart Checkout (stash → checkout → pop), force.

use anyhow::{Result, bail};

use super::refs::{RefKind, Refs};
use super::{Git, GitError, check};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Переключиться на существующую локальную ветку.
    Local(String),
    /// Создать локальную ветку `local`, отслеживающую `remote` (`origin/x`).
    Track { remote: String, local: String },
    /// Detached HEAD на коммите.
    Revision(String),
    /// Новая ветка на коммите с переключением на неё.
    NewBranch { name: String, at: String },
}

impl Target {
    pub fn args(&self, force: bool) -> Vec<String> {
        let mut a = vec!["checkout".to_owned()];
        if force {
            a.push("-f".to_owned());
        }
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        a.extend(match self {
            Target::Local(b) => s(&[b, "--"]),
            Target::Track { remote, local } => s(&["-b", local, "--track", remote, "--"]),
            Target::Revision(id) => s(&["--detach", id, "--"]),
            Target::NewBranch { name, at } => s(&["-b", name, at, "--"]),
        });
        a
    }

    /// Описание результата для строки состояния.
    pub fn done_message(&self) -> String {
        match self {
            Target::Local(b) => format!("Переключено на {b}"),
            Target::Track { remote, local } => format!("Создана ветка {local} для {remote}"),
            Target::Revision(id) => format!("HEAD отсоединён на {}", &id[..id.len().min(8)]),
            Target::NewBranch { name, .. } => format!("Создана ветка {name}"),
        }
    }
}

/// Пункт меню действий над коммитом.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Checkout(Target),
    /// Ввод имени новой ветки от коммита.
    NewBranch(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItem {
    pub label: String,
    pub action: Action,
}

/// Состав меню для коммита `id`.
pub fn menu(refs: &Refs, id: &str) -> Vec<MenuItem> {
    let mut items: Vec<MenuItem> = Vec::new();
    let at = refs.at(id);
    for r in at
        .iter()
        .filter(|r| r.kind == RefKind::Local && !refs.is_current(r))
    {
        items.push(MenuItem {
            label: format!("Checkout {}", r.short),
            action: Action::Checkout(Target::Local(r.short.clone())),
        });
    }
    for r in at.iter().filter(|r| r.kind == RefKind::Remote) {
        let (label, target) = match refs.local(&r.branch) {
            None => (
                format!("Checkout {} → новая ветка {}", r.short, r.branch),
                Target::Track {
                    remote: r.short.clone(),
                    local: r.branch.clone(),
                },
            ),
            Some(l) if l.target != id && !refs.is_current(l) => (
                format!("Checkout {} (локальная для {})", l.short, r.short),
                Target::Local(l.short.clone()),
            ),
            Some(_) => continue,
        };
        if items
            .iter()
            .any(|i| i.action == Action::Checkout(target.clone()))
        {
            continue;
        }
        items.push(MenuItem {
            label,
            action: Action::Checkout(target),
        });
    }
    items.push(MenuItem {
        label: format!("Checkout Revision {}", &id[..id.len().min(8)]),
        action: Action::Checkout(Target::Revision(id.to_owned())),
    });
    items.push(MenuItem {
        label: "New Branch…".to_owned(),
        action: Action::NewBranch(id.to_owned()),
    });
    items
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// git отказался из-за локальных изменений.
    Blocked {
        files: Vec<String>,
        /// Мешают untracked-файлы (для stash нужен `-u`).
        untracked: bool,
    },
}

/// Файлы из сообщения «… would be overwritten by checkout:» (строки с табуляцией).
pub fn parse_blocked(stderr: &str) -> Option<Outcome> {
    if !stderr.contains("would be overwritten by checkout") {
        return None;
    }
    let mut files = Vec::new();
    let mut untracked = false;
    let mut in_list = false;
    for line in stderr.lines() {
        if line.contains("would be overwritten by checkout") {
            in_list = true;
            untracked |= line.contains("untracked");
            continue;
        }
        match line.strip_prefix('\t') {
            Some(f) if in_list => files.push(f.trim().to_owned()),
            _ => in_list = false,
        }
    }
    Some(Outcome::Blocked { files, untracked })
}

pub fn checkout(git: &Git, target: &Target, force: bool) -> Result<Outcome> {
    let args = target.args(force);
    let out = git.output(&args)?;
    if out.status.success() {
        return Ok(Outcome::Done);
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !force && let Some(b) = parse_blocked(&stderr) {
        return Ok(b);
    }
    check(&args, out).map(|_| Outcome::Done)
}

fn stash_top(git: &Git) -> Result<Option<String>> {
    let out = git.output(["rev-parse", "-q", "--verify", "refs/stash"])?;
    Ok(out
        .status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Smart {
    Done,
    /// Изменения не вернулись без конфликта; stash остался в списке.
    Conflict(String),
}

pub const STASH_MESSAGE: &str = "gitea: smart checkout";

/// stash → checkout → stash pop. `pop` вызывается, только если stash действительно создан.
pub fn smart_checkout(git: &Git, target: &Target, untracked: bool) -> Result<Smart> {
    let before = stash_top(git)?;
    let mut args = vec!["stash", "push", "-m", STASH_MESSAGE];
    if untracked {
        args.push("-u");
    }
    git.run(&args)?;
    let after = stash_top(git)?;
    let created = after.is_some() && after != before;
    let restore = |git: &Git| -> Result<()> {
        if created {
            git.run(["stash", "pop", "--index"])
                .or_else(|_| git.run(["stash", "pop"]))?;
        }
        Ok(())
    };
    match checkout(git, target, false) {
        Ok(Outcome::Done) => {}
        Ok(Outcome::Blocked { files, .. }) => {
            restore(git)?;
            bail!("checkout всё равно невозможен: {}", files.join(", "));
        }
        Err(e) => {
            restore(git)?;
            return Err(e);
        }
    }
    if !created {
        return Ok(Smart::Done);
    }
    let out = git.output(["stash", "pop"])?;
    if out.status.success() {
        return Ok(Smart::Done);
    }
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(Smart::Conflict(text.trim().to_owned()))
}

/// Проверка имени ветки через `git check-ref-format --branch`.
pub fn check_branch_name(git: &Git, name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("Введите имя ветки".into());
    }
    match git.output(["check-ref-format", "--branch", name]) {
        Ok(o) if o.status.success() => {}
        Ok(_) => return Err(format!("Недопустимое имя ветки: {name}")),
        Err(e) => return Err(format!("{e:#}")),
    }
    let exists = git
        .output(["show-ref", "--verify", "-q", &format!("refs/heads/{name}")])
        .map(|o| o.status.success())
        .unwrap_or(false);
    if exists {
        return Err(format!("Ветка {name} уже существует"));
    }
    Ok(())
}

/// Сообщение об ошибке git без префикса команды.
pub fn error_text(e: &anyhow::Error) -> String {
    match e.downcast_ref::<GitError>() {
        Some(g) => g.stderr.trim().to_owned(),
        None => format!("{e:#}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_blocked_lists() {
        let tracked = "error: Your local changes to the following files would be overwritten by checkout:\n\
                       \ta.txt\n\tdir/b c.txt\n\
                       Please commit your changes or stash them before you switch branches.\nAborting\n";
        assert_eq!(
            parse_blocked(tracked),
            Some(Outcome::Blocked {
                files: vec!["a.txt".into(), "dir/b c.txt".into()],
                untracked: false
            })
        );
        let untracked = "error: The following untracked working tree files would be overwritten by checkout:\n\
                         \tnew.txt\nPlease move or remove them before you switch branches.\nAborting\n";
        assert_eq!(
            parse_blocked(untracked),
            Some(Outcome::Blocked {
                files: vec!["new.txt".into()],
                untracked: true
            })
        );
        assert_eq!(parse_blocked("error: pathspec 'x' did not match"), None);
    }

    #[test]
    fn menu_rules() {
        let text = "refs/heads/main\0aaa\0\0\0\n\
                    refs/heads/feature\0aaa\0\0\0\n\
                    refs/heads/topic\0bbb\0\0\0\n\
                    refs/remotes/origin/main\0aaa\0\0\0\n\
                    refs/remotes/origin/feature\0aaa\0\0\0\n\
                    refs/remotes/origin/topic\0aaa\0\0\0\n\
                    refs/remotes/origin/fresh\0aaa\0\0\0\n\
                    refs/tags/v1\0aaa\0\0\0\n";
        let refs = Refs::parse(text, &["origin"], Some("aaa".into()), Some("main".into()));
        let labels: Vec<String> = menu(&refs, "aaa").into_iter().map(|i| i.label).collect();
        assert_eq!(
            labels,
            [
                "Checkout feature",
                "Checkout origin/fresh → новая ветка fresh",
                "Checkout topic (локальная для origin/topic)",
                "Checkout Revision aaa",
                "New Branch…",
            ]
        );
        // Текущая ветка в меню не попадает, origin/main при локальной main на том же коммите — тоже.
        let items = menu(&refs, "aaa");
        assert!(
            !items
                .iter()
                .any(|i| i.action == Action::Checkout(Target::Local("main".into())))
        );
        assert_eq!(
            items[1].action,
            Action::Checkout(Target::Track {
                remote: "origin/fresh".into(),
                local: "fresh".into()
            })
        );
    }
}
