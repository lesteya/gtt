//! Запуск git CLI: поиск репозитория, неинтерактивные вызовы, ошибки.

pub mod blob;
pub mod changes;
pub mod checkout;
pub mod commit;
pub mod log;
pub mod refs;

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use anyhow::{Context, Result, bail};

/// Ошибка git-команды: код возврата и stderr. Её можно достать из `anyhow::Error`
/// через `downcast_ref`, чтобы разобрать причину отказа.
#[derive(Debug, Clone)]
pub struct GitError {
    pub args: Vec<String>,
    pub code: Option<i32>,
    pub stderr: String,
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let cmd = self.args.first().map(String::as_str).unwrap_or("");
        let msg = self.stderr.trim();
        if msg.is_empty() {
            match self.code {
                Some(code) => write!(f, "git {cmd}: код возврата {code}"),
                None => write!(f, "git {cmd}: прерван сигналом"),
            }
        } else {
            write!(f, "git {cmd}: {msg}")
        }
    }
}

impl std::error::Error for GitError {}

/// Репозиторий с рабочей копией.
#[derive(Debug, Clone)]
pub struct Git {
    root: PathBuf,
    git_dir: PathBuf,
    /// Дополнительные переменные окружения для всех вызовов (изоляция в тестах).
    env: Vec<(OsString, OsString)>,
}

/// Конфиг, который делает вывод git пригодным для разбора независимо от настроек пользователя.
const STABLE_CONFIG: &[&str] = &["-c", "color.ui=never", "-c", "log.showSignature=false"];

fn base_command(dir: &Path, env: &[(OsString, OsString)]) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).arg("--no-pager").args(STABLE_CONFIG);
    cmd.envs(env.iter().map(|(k, v)| (k, v)));
    cmd.env("LC_ALL", "C")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    cmd
}

impl Git {
    /// Находит репозиторий, содержащий `dir`.
    pub fn discover(dir: &Path) -> Result<Git> {
        Git::discover_with_env(dir, Vec::new())
    }

    /// Как [`Git::discover`], но все вызовы git получают дополнительное окружение.
    pub fn discover_with_env(dir: &Path, env: Vec<(OsString, OsString)>) -> Result<Git> {
        let out = base_command(dir, &env)
            .args(["rev-parse", "--show-toplevel", "--absolute-git-dir"])
            .output()
            .context("не удалось запустить git")?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            if stderr.contains("not a git repository") {
                bail!("{} не находится внутри git-репозитория", dir.display());
            }
            if stderr.contains("must be run in a work tree") {
                bail!("{}: нужен репозиторий с рабочей копией", dir.display());
            }
            bail!("git rev-parse: {}", stderr.trim());
        }
        let text = String::from_utf8(out.stdout).context("путь репозитория не в UTF-8")?;
        let mut lines = text.lines();
        let (Some(root), Some(git_dir)) = (lines.next(), lines.next()) else {
            bail!("git rev-parse: неожиданный вывод {text:?}");
        };
        Ok(Git {
            root: PathBuf::from(root),
            git_dir: PathBuf::from(git_dir),
            env,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    /// Команда для неинтерактивного вызова: стабильная локаль, без пейджера и блокировок.
    pub fn command(&self) -> Command {
        base_command(&self.root, &self.env)
    }

    /// Команда для интерактивного вызова (редактор, сообщения для пользователя):
    /// окружение и терминал наследуются как есть.
    pub fn interactive_command(&self) -> Command {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(&self.root);
        cmd.envs(self.env.iter().map(|(k, v)| (k, v)));
        cmd
    }

    /// Окружение, переданное в [`Git::discover_with_env`]; нужно дочерним процессам.
    pub fn env(&self) -> &[(OsString, OsString)] {
        &self.env
    }

    /// Запускает git и возвращает полный результат без проверки кода возврата.
    pub fn output<I, S>(&self, args: I) -> Result<Output>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.command()
            .args(args)
            .output()
            .context("не удалось запустить git")
    }

    /// Запускает git и возвращает stdout; при ненулевом коде возврата — [`GitError`].
    pub fn run<I, S>(&self, args: I) -> Result<Vec<u8>>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let args: Vec<_> = args.into_iter().map(|a| a.as_ref().to_owned()).collect();
        let out = self.output(&args)?;
        check(&args, out).map(|o| o.stdout)
    }

    /// Как [`Git::run`], но stdout — UTF-8 (с заменой некорректных байтов).
    pub fn run_text<I, S>(&self, args: I) -> Result<String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let out = self.run(args)?;
        Ok(match String::from_utf8(out) {
            Ok(s) => s,
            Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
        })
    }
}

/// Превращает неуспешный результат в [`GitError`].
pub fn check<S: AsRef<OsStr>>(args: &[S], out: Output) -> Result<Output> {
    if out.status.success() {
        return Ok(out);
    }
    Err(GitError {
        args: args
            .iter()
            .map(|a| a.as_ref().to_string_lossy().into_owned())
            .collect(),
        code: out.status.code(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
    .into())
}
