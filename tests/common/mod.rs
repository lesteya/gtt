//! Репозитории-фикстуры: настоящий git во временной папке, фиксированные даты,
//! изолированный конфиг.
#![allow(dead_code)]

pub mod pty;

use std::cell::Cell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use gitea::git::Git;

/// 2026-01-01 00:00 UTC.
const BASE_TIME: i64 = 1_767_225_600;

pub struct Repo {
    _tmp: tempfile::TempDir,
    pub home: PathBuf,
    pub work: PathBuf,
    tick: Cell<i64>,
}

impl Repo {
    pub fn new() -> Repo {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let home = root.join("home");
        let work = root.join("work");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(home.join("gitconfig"), "").unwrap();
        let repo = Repo {
            _tmp: tmp,
            home,
            work,
            tick: Cell::new(0),
        };
        repo.git(&["init", "-q", "-b", "main"]);
        repo
    }

    /// Окружение, изолирующее git от настроек пользователя.
    pub fn env(&self) -> Vec<(OsString, OsString)> {
        let t = format!("@{} +0000", BASE_TIME + self.tick.get() * 60);
        [
            (
                "GIT_CONFIG_GLOBAL",
                self.home.join("gitconfig").into_os_string(),
            ),
            ("GIT_CONFIG_NOSYSTEM", "1".into()),
            ("HOME", self.home.clone().into_os_string()),
            (
                "XDG_CONFIG_HOME",
                self.home.join(".config").into_os_string(),
            ),
            ("TZ", "UTC".into()),
            ("GIT_AUTHOR_NAME", "Tester".into()),
            ("GIT_AUTHOR_EMAIL", "tester@example.com".into()),
            ("GIT_COMMITTER_NAME", "Tester".into()),
            ("GIT_COMMITTER_EMAIL", "tester@example.com".into()),
            ("GIT_AUTHOR_DATE", t.clone().into()),
            ("GIT_COMMITTER_DATE", t.into()),
        ]
        .into_iter()
        .map(|(k, v)| (OsString::from(k), v))
        .collect()
    }

    pub fn path(&self) -> &Path {
        &self.work
    }

    /// `gitea::git::Git` для этого репозитория с тем же изолированным окружением.
    pub fn gitea(&self) -> Git {
        Git::discover_with_env(&self.work, self.env()).unwrap()
    }

    /// Запускает git; паникует при ошибке. Возвращает stdout без пробелов по краям.
    pub fn git(&self, args: &[&str]) -> String {
        let out = self.git_output(args);
        assert!(
            out.status.success(),
            "git {args:?} упал: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    pub fn git_output(&self, args: &[&str]) -> std::process::Output {
        Command::new("git")
            .current_dir(&self.work)
            .args(args)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .envs(self.env())
            .output()
            .unwrap()
    }

    pub fn write(&self, path: &str, content: &str) {
        let p = self.work.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, content).unwrap();
    }

    pub fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.work.join(path)).unwrap()
    }

    pub fn exists(&self, path: &str) -> bool {
        self.work.join(path).exists()
    }

    fn advance(&self) {
        self.tick.set(self.tick.get() + 1);
    }

    /// Коммит, меняющий файл `<name>.txt`. Возвращает его хеш.
    pub fn commit(&self, name: &str) -> String {
        self.commit_files(name, &[(&format!("{name}.txt"), name)])
    }

    pub fn commit_files(&self, msg: &str, files: &[(&str, &str)]) -> String {
        self.advance();
        for (path, content) in files {
            self.write(path, content);
            self.git(&["add", "--", path]);
        }
        self.git(&["commit", "-q", "--allow-empty", "-m", msg]);
        self.head()
    }

    /// Merge ветки с несвязанной историей.
    pub fn advance_merge_unrelated(&self, branch: &str) -> String {
        self.advance();
        self.git(&[
            "merge",
            "-q",
            "--no-ff",
            "--no-edit",
            "--allow-unrelated-histories",
            "-m",
            &format!("merge {branch}"),
            branch,
        ]);
        self.head()
    }

    pub fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"])
    }

    pub fn branch(&self, name: &str) {
        self.git(&["branch", name]);
    }

    pub fn checkout(&self, name: &str) {
        self.git(&["checkout", "-q", name]);
    }

    pub fn checkout_new(&self, name: &str) {
        self.git(&["checkout", "-q", "-b", name]);
    }

    /// Merge-коммит (всегда `--no-ff`).
    pub fn merge(&self, msg: &str, branches: &[&str]) -> String {
        self.advance();
        let mut args = vec!["merge", "-q", "--no-ff", "--no-edit", "-m", msg];
        args.extend_from_slice(branches);
        self.git(&args);
        self.head()
    }
}
