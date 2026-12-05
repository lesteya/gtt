mod common;

use common::Repo;
use gitea::git::checkout::{self, Outcome, Smart, Target, check_branch_name, smart_checkout};

/// main: f.txt = "1\n2\n3\n"; other: f.txt с изменённой первой строкой.
fn two_branches() -> Repo {
    let r = Repo::new();
    r.commit_files("base", &[("f.txt", "1\n2\n3\n")]);
    r.checkout_new("other");
    r.commit_files("other", &[("f.txt", "one\n2\n3\n"), ("o.txt", "o\n")]);
    r.checkout("main");
    r
}

fn current(r: &Repo) -> String {
    r.git(&["rev-parse", "--abbrev-ref", "HEAD"])
}

fn stash_count(r: &Repo) -> usize {
    r.git(&["stash", "list"]).lines().count()
}

#[test]
fn local_branch_revision_and_new_branch() {
    let r = two_branches();
    let g = r.gitea();
    assert_eq!(
        checkout::checkout(&g, &Target::Local("other".into()), false).unwrap(),
        Outcome::Done
    );
    assert_eq!(current(&r), "other");
    let base = r.git(&["rev-parse", "main"]);
    checkout::checkout(&g, &Target::Revision(base.clone()), false).unwrap();
    assert_eq!(current(&r), "HEAD");
    assert_eq!(r.head(), base);
    let t = Target::NewBranch {
        name: "fix/x".into(),
        at: base.clone(),
    };
    checkout::checkout(&g, &t, false).unwrap();
    assert_eq!(current(&r), "fix/x");
    assert_eq!(r.head(), base);
    assert!(
        check_branch_name(&g, "fix/x")
            .unwrap_err()
            .contains("уже существует")
    );
    assert!(check_branch_name(&g, "bad..name").is_err());
    assert!(check_branch_name(&g, "").is_err());
    assert!(check_branch_name(&g, "good-name").is_ok());
}

#[test]
fn tracking_branch_from_remote() {
    let r = two_branches();
    let remote = tempfile::tempdir().unwrap();
    r.git(&["remote", "add", "origin", remote.path().to_str().unwrap()]);
    let other = r.git(&["rev-parse", "other"]);
    r.git(&["update-ref", "refs/remotes/origin/feature", &other]);
    let t = Target::Track {
        remote: "origin/feature".into(),
        local: "feature".into(),
    };
    checkout::checkout(&r.gitea(), &t, false).unwrap();
    assert_eq!(current(&r), "feature");
    assert_eq!(
        r.git(&["rev-parse", "--abbrev-ref", "feature@{upstream}"]),
        "origin/feature"
    );
}

#[test]
fn refused_because_of_tracked_and_untracked_files() {
    let r = two_branches();
    let g = r.gitea();
    r.write("f.txt", "1\n2\nlocal\n");
    let out = checkout::checkout(&g, &Target::Local("other".into()), false).unwrap();
    assert_eq!(
        out,
        Outcome::Blocked {
            files: vec!["f.txt".into()],
            untracked: false
        }
    );
    assert_eq!(current(&r), "main");
    r.git(&["checkout", "--", "f.txt"]);
    r.write("o.txt", "мешает\n");
    let out = checkout::checkout(&g, &Target::Local("other".into()), false).unwrap();
    assert_eq!(
        out,
        Outcome::Blocked {
            files: vec!["o.txt".into()],
            untracked: true
        }
    );
}

#[test]
fn smart_checkout_restores_changes() {
    let r = two_branches();
    r.write("f.txt", "1\n2\nlocal\n");
    let res = smart_checkout(&r.gitea(), &Target::Local("other".into()), false).unwrap();
    assert_eq!(res, Smart::Done);
    assert_eq!(current(&r), "other");
    assert_eq!(r.read("f.txt"), "one\n2\nlocal\n");
    assert_eq!(stash_count(&r), 0);
}

#[test]
fn smart_checkout_conflict_keeps_stash() {
    let r = two_branches();
    r.write("f.txt", "uno\n2\n3\n");
    let res = smart_checkout(&r.gitea(), &Target::Local("other".into()), false).unwrap();
    assert!(
        matches!(res, Smart::Conflict(ref t) if t.contains("CONFLICT")),
        "{res:?}"
    );
    assert_eq!(current(&r), "other");
    assert_eq!(stash_count(&r), 1);
    assert!(r.git(&["stash", "list"]).contains(checkout::STASH_MESSAGE));
}

#[test]
fn smart_checkout_with_untracked_files() {
    let r = two_branches();
    r.write("o.txt", "мой\n");
    let res = smart_checkout(&r.gitea(), &Target::Local("other".into()), true).unwrap();
    // o.txt есть в other: возврат untracked-файла конфликтует, stash остаётся.
    assert!(matches!(res, Smart::Conflict(_)), "{res:?}");
    assert_eq!(current(&r), "other");
    assert_eq!(r.read("o.txt"), "o\n");
    assert_eq!(stash_count(&r), 1);
}

#[test]
fn foreign_stash_is_not_touched() {
    let r = two_branches();
    r.write("f.txt", "1\n2\nчужое\n");
    r.git(&["stash", "push", "-m", "foreign"]);
    assert_eq!(stash_count(&r), 1);
    // Чистое дерево: stash не создаётся, значит и pop не вызывается.
    let res = smart_checkout(&r.gitea(), &Target::Local("other".into()), false).unwrap();
    assert_eq!(res, Smart::Done);
    assert_eq!(stash_count(&r), 1);
    assert!(r.git(&["stash", "list"]).contains("foreign"));
    // С изменениями: снимается и возвращается только свой stash.
    r.checkout("main");
    r.write("f.txt", "1\n2\nсвоё\n");
    let res = smart_checkout(&r.gitea(), &Target::Local("other".into()), false).unwrap();
    assert_eq!(res, Smart::Done);
    assert_eq!(r.read("f.txt"), "one\n2\nсвоё\n");
    assert_eq!(stash_count(&r), 1);
    assert!(r.git(&["stash", "list"]).contains("foreign"));
}

#[test]
fn force_checkout_discards_changes() {
    let r = two_branches();
    r.write("f.txt", "1\n2\nlocal\n");
    r.write("o.txt", "мешает\n");
    checkout::checkout(&r.gitea(), &Target::Local("other".into()), true).unwrap();
    assert_eq!(current(&r), "other");
    assert_eq!(r.read("f.txt"), "one\n2\n3\n");
    assert_eq!(r.read("o.txt"), "o\n");
}
