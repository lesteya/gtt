//! Коммит отмеченных файлов: `git commit --only` с их текущим содержимым.
//! Staged-изменения неотмеченных файлов остаются в индексе.

use std::io::Write;
use std::process::Command;

use anyhow::{Context, Result};

use super::Git;
use super::changes::FileChange;

/// Что и как коммитить.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub amend: bool,
    /// Пути для `--only` (у переименований — оба). Пусто при amend — правка только сообщения.
    pub paths: Vec<String>,
    /// Отмеченные untracked-файлы: перед коммитом `git add -N`, при отмене — откат.
    pub intent: Vec<String>,
    /// Идёт merge/cherry-pick/rebase: частичный коммит невозможен, делается `git add` и обычный коммит.
    pub in_progress: Option<&'static str>,
}

/// Незавершённая операция, при которой git запрещает частичный коммит.
pub fn in_progress(git: &Git) -> Option<&'static str> {
    let d = git.git_dir();
    [
        ("MERGE_HEAD", "merge"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("rebase-merge", "rebase"),
        ("rebase-apply", "rebase"),
    ]
    .into_iter()
    .find(|(f, _)| d.join(f).exists())
    .map(|(_, name)| name)
}

pub fn plan(files: &[&FileChange], amend: bool, in_progress: Option<&'static str>) -> Plan {
    let mut paths = Vec::new();
    let mut intent = Vec::new();
    for f in files {
        paths.push(f.path.clone());
        if f.status == 'R'
            && let Some(old) = &f.old_path
        {
            paths.push(old.clone());
        }
        if f.status == '?' {
            intent.push(f.path.clone());
        }
    }
    Plan {
        amend,
        paths,
        intent,
        in_progress,
    }
}

/// Редактор сообщения выбирает git; если он нигде не настроен — nvim.
pub fn needs_default_editor(git: &Git) -> bool {
    let env_set = |k: &str| {
        git.env()
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| !v.is_empty())
            .or_else(|| std::env::var_os(k).map(|v| !v.is_empty()))
            .unwrap_or(false)
    };
    if ["GIT_EDITOR", "VISUAL", "EDITOR"]
        .iter()
        .any(|k| env_set(k))
    {
        return false;
    }
    git.run_text(["config", "core.editor"])
        .map(|s| s.trim().is_empty())
        .unwrap_or(true)
}

fn pathspec_file(paths: &[String]) -> Result<tempfile::NamedTempFile> {
    let mut f = tempfile::NamedTempFile::new().context("не удалось создать временный файл")?;
    for p in paths {
        f.write_all(p.as_bytes())?;
        f.write_all(b"\0")?;
    }
    f.flush()?;
    Ok(f)
}

fn from_file(f: &tempfile::NamedTempFile) -> [String; 2] {
    [
        format!("--pathspec-from-file={}", f.path().display()),
        "--pathspec-file-nul".to_owned(),
    ]
}

/// Команда `git commit` для плана (терминал наследуется: редактор открывает git).
pub fn command(git: &Git, plan: &Plan, spec: Option<&tempfile::NamedTempFile>) -> Command {
    let mut cmd = git.interactive_command();
    if plan.in_progress.is_some() {
        cmd.arg("commit");
    } else {
        cmd.args(["--literal-pathspecs", "commit", "--only"]);
        if let Some(f) = spec {
            cmd.args(from_file(f));
        }
    }
    if plan.amend {
        cmd.arg("--amend");
    }
    if needs_default_editor(git) {
        cmd.env("GIT_EDITOR", "nvim");
    }
    cmd
}

/// Подготовка индекса и коммит. Возвращает `true`, если коммит создан.
/// При отмене или ошибке добавленные через `-N` файлы возвращаются в untracked.
pub fn run(git: &Git, plan: &Plan) -> Result<bool> {
    let spec = (!plan.paths.is_empty())
        .then(|| pathspec_file(&plan.paths))
        .transpose()?;
    if plan.in_progress.is_some() {
        if let Some(f) = &spec {
            let mut args = vec!["--literal-pathspecs".to_owned(), "add".into(), "-A".into()];
            args.extend(from_file(f));
            git.run(&args)?;
        }
    } else if !plan.intent.is_empty() {
        let f = pathspec_file(&plan.intent)?;
        let mut args = vec!["--literal-pathspecs".to_owned(), "add".into(), "-N".into()];
        args.extend(from_file(&f));
        git.run(&args)?;
    }
    let status = command(git, plan, spec.as_ref())
        .status()
        .context("не удалось запустить git commit")?;
    if !status.success() && plan.in_progress.is_none() && !plan.intent.is_empty() {
        undo_intent(git, &plan.intent)?;
    }
    Ok(status.success())
}

/// Возвращает intent-to-add файлы в untracked.
pub fn undo_intent(git: &Git, paths: &[String]) -> Result<()> {
    let f = pathspec_file(paths)?;
    let mut args = vec![
        "--literal-pathspecs".to_owned(),
        "reset".into(),
        "-q".into(),
    ];
    args.extend(from_file(&f));
    if git.run(&args).is_err() {
        // Ветка без коммитов: reset невозможен, убираем из индекса напрямую.
        let mut args = vec![
            "--literal-pathspecs".to_owned(),
            "rm".into(),
            "-q".into(),
            "--cached".into(),
        ];
        args.extend(from_file(&f));
        git.run(&args)?;
    }
    Ok(())
}

/// Последний коммит одной строкой для сообщения.
pub fn last_commit(git: &Git) -> String {
    git.run_text(["log", "-1", "--format=%h %s"])
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}
