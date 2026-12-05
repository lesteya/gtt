mod common;

use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;

use common::Repo;
use gitea::git::Git;
use gitea::git::changes::{FileChange, worktree_changes};
use gitea::git::commit::{self, plan};

/// Git с редактором-заглушкой: пишет `msg` в файл сообщения (пустая строка — отмена).
fn git_with_editor(r: &Repo, msg: &str) -> Git {
    let script = r.home.join(format!("editor-{}.sh", msg.len()));
    let body = if msg.is_empty() {
        "#!/bin/sh\n: > \"$1\"\n".to_owned()
    } else {
        format!("#!/bin/sh\nprintf '%s\\n' '{msg}' > \"$1\"\n")
    };
    std::fs::write(&script, body).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut env = r.env();
    env.push((OsString::from("GIT_EDITOR"), script.into_os_string()));
    Git::discover_with_env(r.path(), env).unwrap()
}

fn status(r: &Repo) -> Vec<FileChange> {
    worktree_changes(&r.gitea()).unwrap()
}

fn pick<'a>(st: &'a [FileChange], paths: &[&str]) -> Vec<&'a FileChange> {
    st.iter()
        .filter(|f| paths.contains(&f.path.as_str()))
        .collect()
}

fn files_in_head(r: &Repo) -> Vec<String> {
    let mut v: Vec<String> = r
        .git(&["show", "--name-status", "--format=", "HEAD"])
        .lines()
        .map(str::to_owned)
        .collect();
    v.sort();
    v
}

fn base() -> Repo {
    let r = Repo::new();
    r.commit_files(
        "base",
        &[
            ("a.txt", "a\n"),
            ("b.txt", "b\n"),
            ("c.txt", "c\n"),
            ("d.txt", "d\n"),
        ],
    );
    r
}

#[test]
fn only_checked_files_go_into_commit() {
    let r = base();
    r.write("a.txt", "a2\n");
    r.write("b.txt", "b2\n");
    r.write("c.txt", "c2\n");
    r.git(&["add", "c.txt"]);
    r.write("new file.txt", "new\n");
    r.write("unchecked.txt", "u\n");
    std::fs::remove_file(r.path().join("d.txt")).unwrap();
    let st = status(&r);
    let p = plan(&pick(&st, &["a.txt", "new file.txt", "d.txt"]), false, None);
    assert_eq!(p.intent, ["new file.txt"]);
    assert!(commit::run(&git_with_editor(&r, "partial"), &p).unwrap());
    assert_eq!(r.git(&["log", "-1", "--format=%s"]), "partial");
    assert_eq!(
        files_in_head(&r),
        ["A\tnew file.txt", "D\td.txt", "M\ta.txt"]
    );
    // Staged c.txt без галочки остался staged, b.txt — изменённым, unchecked.txt — untracked.
    assert_eq!(r.git(&["diff", "--cached", "--name-only"]), "c.txt");
    assert_eq!(r.git(&["diff", "--name-only"]), "b.txt");
    assert_eq!(
        r.git(&["ls-files", "--others", "--exclude-standard"]),
        "unchecked.txt"
    );
    assert_eq!(r.git(&["show", "HEAD:a.txt"]), "a2");
}

#[test]
fn cancelled_commit_returns_untracked() {
    let r = base();
    r.write("a.txt", "a2\n");
    r.write("n.txt", "n\n");
    let st = status(&r);
    let head = r.head();
    let p = plan(&pick(&st, &["a.txt", "n.txt"]), false, None);
    assert!(!commit::run(&git_with_editor(&r, ""), &p).unwrap());
    assert_eq!(r.head(), head);
    let porcelain = r.git(&["status", "--porcelain"]);
    assert!(porcelain.contains("?? n.txt"), "{porcelain}");
    assert_eq!(r.git(&["diff", "--name-only"]), "a.txt");
    assert_eq!(r.git(&["diff", "--cached", "--name-only"]), "");
}

#[test]
fn amend_with_files_and_message_only() {
    let r = base();
    r.write("a.txt", "a2\n");
    let st = status(&r);
    let p = plan(&pick(&st, &["a.txt"]), true, None);
    assert!(commit::run(&git_with_editor(&r, "amended"), &p).unwrap());
    assert_eq!(r.git(&["rev-list", "--count", "HEAD"]), "1");
    assert_eq!(r.git(&["log", "-1", "--format=%s"]), "amended");
    assert_eq!(r.git(&["show", "HEAD:a.txt"]), "a2");
    // Без отмеченных файлов — только сообщение, изменения не попадают.
    r.write("b.txt", "b2\n");
    let p = plan(&[], true, None);
    assert!(p.paths.is_empty());
    assert!(commit::run(&git_with_editor(&r, "message only"), &p).unwrap());
    assert_eq!(r.git(&["log", "-1", "--format=%s"]), "message only");
    assert_eq!(r.git(&["show", "HEAD:b.txt"]), "b");
    assert_eq!(r.git(&["diff", "--name-only"]), "b.txt");
}

#[test]
fn renamed_file_commits_both_paths() {
    let r = base();
    r.git(&["mv", "a.txt", "z.txt"]);
    let st = status(&r);
    let renamed: Vec<&FileChange> = st.iter().filter(|f| f.status == 'R').collect();
    assert_eq!(renamed.len(), 1);
    let p = plan(&renamed, false, None);
    assert_eq!(p.paths, ["z.txt", "a.txt"]);
    assert!(commit::run(&git_with_editor(&r, "rename"), &p).unwrap());
    assert_eq!(r.git(&["status", "--porcelain"]), "");
}

#[test]
fn merge_in_progress_uses_add_and_plain_commit() {
    let r = base();
    r.checkout_new("side");
    r.commit_files("side", &[("a.txt", "side\n")]);
    r.checkout("main");
    r.commit_files("main", &[("a.txt", "main\n")]);
    let out = r.git_output(&["merge", "side"]);
    assert!(!out.status.success());
    let g = r.gitea();
    assert_eq!(commit::in_progress(&g), Some("merge"));
    r.write("a.txt", "resolved\n");
    let st = status(&r);
    let p = plan(&pick(&st, &["a.txt"]), false, commit::in_progress(&g));
    assert!(commit::run(&git_with_editor(&r, "merged"), &p).unwrap());
    assert_eq!(
        r.git(&["rev-list", "--parents", "-n1", "HEAD"])
            .split(' ')
            .count(),
        3
    );
    assert_eq!(r.git(&["show", "HEAD:a.txt"]), "resolved");
    assert_eq!(commit::in_progress(&g), None);
}

#[test]
fn default_editor_only_when_nothing_configured() {
    let r = base();
    let user_editor = ["GIT_EDITOR", "VISUAL", "EDITOR"]
        .iter()
        .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()));
    assert_eq!(commit::needs_default_editor(&r.gitea()), !user_editor);
    assert!(!commit::needs_default_editor(&git_with_editor(&r, "x")));
    r.git(&["config", "core.editor", "vim"]);
    assert!(!commit::needs_default_editor(&r.gitea()));
}
