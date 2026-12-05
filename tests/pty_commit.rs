mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use common::Repo;
use common::pty::{Options, Term};

fn editor(r: &Repo, name: &str, msg: &str) -> PathBuf {
    let script = r.home.join(name);
    let body = if msg.is_empty() {
        "#!/bin/sh\n: > \"$1\"\n".to_owned()
    } else {
        format!("#!/bin/sh\nprintf '%s\\n' '{msg}' > \"$1\"\n")
    };
    std::fs::write(&script, body).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

fn fixture() -> Repo {
    let r = Repo::new();
    r.commit_files("base", &[("a.txt", "a\n"), ("b.txt", "b\n")]);
    r.write("a.txt", "a2\n");
    r.write("b.txt", "b2\n");
    r.write("new.txt", "n\n");
    r
}

fn spawn(r: &Repo, script: &Path) -> Term {
    let opts = Options {
        env: vec![("GIT_EDITOR".into(), script.display().to_string())],
        ..Options::default()
    };
    Term::spawn(r, &["commit"], opts)
}

#[test]
fn commit_checked_files_with_editor() {
    let r = fixture();
    let script = editor(&r, "ed.sh", "from gitea");
    let mut t = spawn(&r, &script);
    t.wait_for("Изменения · 2/3");
    // Курсор на a.txt: снять галочку, отметить new.txt.
    t.send("x");
    t.wait_for("Изменения · 1/3");
    t.send("jjx");
    t.wait_for("Изменения · 2/3");
    t.send("c");
    t.wait_for("Коммит создан");
    t.wait_for("from gitea");
    // Список перечитан: остался только a.txt, галочка с него снята.
    t.wait_for("Изменения · 0/1");
    assert_eq!(r.git(&["log", "-1", "--format=%s"]), "from gitea");
    let files = r.git(&["show", "--name-only", "--format=", "HEAD"]);
    assert_eq!(files, "b.txt\nnew.txt");
    t.send("q");
    assert!(t.wait_exit().success());
}

#[test]
fn cancelled_commit_waits_for_enter_and_restores_untracked() {
    let r = fixture();
    let script = editor(&r, "cancel.sh", "");
    let mut t = spawn(&r, &script);
    t.wait_for("Изменения · 2/3");
    t.send("a");
    t.wait_for("Изменения · 3/3");
    let head = r.head();
    t.send("c");
    t.wait_for("Enter — вернуться в gitea");
    t.send("\r");
    t.wait_for("Коммит не создан");
    t.wait_for("Изменения · 3/3");
    assert_eq!(r.head(), head);
    assert!(r.git(&["status", "--porcelain"]).contains("?? new.txt"));
    t.send("q");
    assert!(t.wait_exit().success());
}
