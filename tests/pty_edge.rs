mod common;

use std::os::unix::fs::PermissionsExt;

use common::Repo;
use common::pty::{Options, Term};

#[test]
fn empty_repository_log_and_commit() {
    let r = Repo::new();
    let mut t = Term::spawn(&r, &[], Options::default());
    t.wait_for("В репозитории нет коммитов");
    t.send(" \rjkgG");
    t.send("q");
    assert!(t.wait_exit().success());

    r.write("a.txt", "a\n");
    r.write("dir/b.txt", "b\n");
    r.git(&["add", "dir/b.txt"]);
    let script = r.home.join("ed.sh");
    std::fs::write(&script, "#!/bin/sh\nprintf 'first\\n' > \"$1\"\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let opts = Options {
        env: vec![("GIT_EDITOR".into(), script.display().to_string())],
        ..Options::default()
    };
    let mut t = Term::spawn(&r, &["commit"], opts);
    t.wait_for("Изменения · 1/2");
    // Отметить и untracked a.txt.
    t.send("a");
    t.wait_for("Изменения · 2/2");
    // Сплит нового файла: слева файла нет.
    t.send("j ");
    t.wait_for("файла нет");
    t.send("qc");
    t.wait_for("Коммит создан");
    t.wait_for("Нет изменений");
    assert_eq!(r.git(&["log", "--format=%s"]), "first");
    t.send("q");
    assert!(t.wait_exit().success());
}

#[test]
fn detached_head_and_text_mode_in_tmux_like_terminal() {
    let r = Repo::new();
    r.commit("c1");
    r.commit("c2");
    r.git(&["checkout", "-q", "--detach", "HEAD~1"]);
    let opts = Options {
        env: vec![
            ("TERM_PROGRAM".into(), "tmux".into()),
            ("GITEA_GRAPH".into(), "auto".into()),
        ],
        ..Options::default()
    };
    let mut t = Term::spawn(&r, &[], opts);
    t.wait_for("Лог · detached HEAD");
    t.wait_for(" HEAD ");
    t.send("q");
    assert!(t.wait_exit().success());
}

#[test]
fn bare_repository_is_rejected() {
    let r = Repo::new();
    r.commit("c1");
    let bare = r.home.join("bare.git");
    r.git(&["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_gitea"))
        .current_dir(&bare)
        .envs(r.env())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("рабочей копией"), "{err}");
}
