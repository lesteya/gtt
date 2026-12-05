mod common;

use common::Repo;
use insta::assert_snapshot;

fn graph(repo: &Repo) -> String {
    gitea::debug::layout_text(&repo.gitea(), None).unwrap()
}

#[test]
fn linear_history() {
    let r = Repo::new();
    for c in ["c1", "c2", "c3", "c4"] {
        r.commit(c);
    }
    assert_snapshot!(graph(&r));
}

#[test]
fn branch_and_merge() {
    let r = Repo::new();
    r.commit("c1");
    r.commit("c2");
    r.checkout_new("feature");
    r.commit("f1");
    r.commit("f2");
    r.checkout("main");
    r.commit("c3");
    r.merge("merge feature", &["feature"]);
    r.commit("c4");
    assert_snapshot!(graph(&r));
}

#[test]
fn long_merge_edge() {
    let r = Repo::new();
    r.commit("c1");
    r.checkout_new("old");
    r.commit("o1");
    r.checkout("main");
    for c in ["c2", "c3", "c4", "c5", "c6"] {
        r.commit(c);
    }
    r.merge("merge old", &["old"]);
    assert_snapshot!(graph(&r));
}

#[test]
fn main_is_ancestor_of_branches() {
    let r = Repo::new();
    r.commit("c1");
    r.commit("c2");
    r.checkout_new("feature");
    r.commit("f1");
    r.commit("f2");
    r.checkout("main");
    r.checkout_new("other");
    r.commit("o1");
    r.checkout("feature");
    r.commit("f3");
    assert_snapshot!(graph(&r));
}

#[test]
fn main_below_fresh_branch() {
    let r = Repo::new();
    r.commit("c1");
    r.checkout_new("feature");
    r.commit("f1");
    r.checkout("main");
    r.commit("c2");
    r.checkout("feature");
    r.commit("f2");
    r.commit("f3");
    assert_snapshot!(graph(&r));
}

#[test]
fn merge_main_into_branch() {
    let r = Repo::new();
    r.commit("c1");
    r.checkout_new("feature");
    r.commit("f1");
    r.checkout("main");
    r.commit("c2");
    r.checkout("feature");
    r.merge("merge main into feature", &["main"]);
    r.commit("f2");
    r.checkout("main");
    r.commit("c3");
    r.merge("merge feature", &["feature"]);
    assert_snapshot!(graph(&r));
}

#[test]
fn octopus_merge() {
    let r = Repo::new();
    r.commit("c1");
    for b in ["x", "y", "z"] {
        r.checkout("main");
        r.checkout_new(b);
        r.commit(&format!("{b}1"));
    }
    r.checkout("main");
    r.commit("c2");
    r.merge("octopus", &["x", "y", "z"]);
    assert_snapshot!(graph(&r));
}

#[test]
fn two_roots() {
    let r = Repo::new();
    r.commit("c1");
    r.commit("c2");
    r.git(&["checkout", "-q", "--orphan", "docs"]);
    r.git(&["rm", "-rfq", "."]);
    r.commit("d1");
    r.commit("d2");
    r.checkout("main");
    r.commit("c3");
    r.advance_merge_unrelated("docs");
    assert_snapshot!(graph(&r));
}

#[test]
fn criss_cross() {
    let r = Repo::new();
    r.commit("c1");
    r.checkout_new("b");
    r.commit("b1");
    r.checkout("main");
    r.commit("c2");
    let c2 = r.head();
    r.checkout("b");
    let b1 = r.head();
    r.merge("merge main into b", &[&c2]);
    r.checkout("main");
    r.merge("merge b1 into main", &[&b1]);
    r.commit("c3");
    r.checkout("b");
    r.commit("b2");
    r.checkout("main");
    r.merge("merge b", &["b"]);
    assert_snapshot!(graph(&r));
}

#[test]
fn tags_remotes_and_detached_head() {
    let r = Repo::new();
    r.commit("c1");
    r.git(&["tag", "-a", "-m", "release", "v1"]);
    r.commit("c2");
    r.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    r.commit("c3");
    r.git(&["checkout", "-q", "--detach", "HEAD~1"]);
    assert_snapshot!(graph(&r));
}
