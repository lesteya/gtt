mod common;

use common::Repo;
use gitea::git::changes::{FileChange, commit_changes};

fn summary(ch: &[FileChange]) -> Vec<String> {
    let mut v: Vec<String> = ch
        .iter()
        .map(|c| match &c.old_path {
            Some(o) => format!("{} {} <- {}", c.status, c.path, o),
            None => format!("{} {}", c.status, c.path),
        })
        .collect();
    v.sort();
    v
}

#[test]
fn statuses_renames_and_unusual_paths() {
    let r = Repo::new();
    let long = "строка\n".repeat(30);
    let first = r.commit_files(
        "init",
        &[
            ("a.txt", "a\n"),
            ("dir/b.txt", "b\n"),
            ("old name.txt", &long),
            ("Привет/мир.txt", "hi\n"),
        ],
    );
    r.write("a.txt", "a2\n");
    r.git(&["rm", "-q", "dir/b.txt"]);
    r.git(&["mv", "old name.txt", "new name.txt"]);
    r.write("c d/ё ж.txt", "new\n");
    r.git(&["add", "-A"]);
    let second = r.commit_files("second", &[]);
    let git = r.gitea();

    let ch = commit_changes(&git, &second, true).unwrap();
    assert_eq!(
        summary(&ch),
        [
            "A c d/ё ж.txt",
            "D dir/b.txt",
            "M a.txt",
            "R new name.txt <- old name.txt",
        ]
    );
    let a = ch.iter().find(|c| c.path == "a.txt").unwrap();
    assert_eq!(
        a.old_id.as_deref(),
        Some(r.git(&["rev-parse", &format!("{first}:a.txt")]).as_str())
    );
    assert_eq!(
        a.new_id.as_deref(),
        Some(r.git(&["rev-parse", &format!("{second}:a.txt")]).as_str())
    );
    assert_eq!(a.new_mode, 0o100644);
    let d = ch.iter().find(|c| c.status == 'D').unwrap();
    assert!(d.new_id.is_none() && d.old_id.is_some());
    let added = ch.iter().find(|c| c.status == 'A').unwrap();
    assert!(added.old_id.is_none() && added.new_id.is_some());

    // Корневой коммит: всё добавлено.
    let root = commit_changes(&git, &first, false).unwrap();
    assert_eq!(
        summary(&root),
        [
            "A a.txt",
            "A dir/b.txt",
            "A old name.txt",
            "A Привет/мир.txt"
        ]
    );
}

#[test]
fn merge_is_compared_with_first_parent() {
    let r = Repo::new();
    r.commit("base");
    r.checkout_new("f");
    r.commit("feature");
    r.checkout("main");
    r.commit("main2");
    let m = r.merge("merge f", &["f"]);
    let ch = commit_changes(&r.gitea(), &m, true).unwrap();
    assert_eq!(summary(&ch), ["A feature.txt"]);
}
