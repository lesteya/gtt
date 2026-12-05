mod common;

use common::Repo;
use common::pty::{Options, Term};

fn repo() -> Repo {
    let r = Repo::new();
    r.commit_files("base", &[("f.txt", "1\n2\n3\n")]);
    r.checkout_new("other");
    r.commit_files("on other", &[("f.txt", "one\n2\n3\n")]);
    r.checkout("main");
    r
}

#[test]
fn menu_checkout_branch_and_new_branch() {
    let r = repo();
    let mut t = Term::spawn(&r, &[], Options::default());
    t.wait_for("Лог · main");
    // Выбран HEAD (base); ветка other — строкой выше.
    t.send("k");
    t.wait_for("Ветки: other");
    t.send("\r");
    t.wait_for("Действия");
    t.wait_for("Checkout other");
    t.wait_for("Checkout Revision");
    t.wait_for("New Branch");
    t.send("\r");
    t.wait_for("Лог · other");
    t.wait_for("Переключено на other");
    assert_eq!(r.git(&["rev-parse", "--abbrev-ref", "HEAD"]), "other");

    // New Branch: Enter, вниз до пункта, ввод имени.
    t.send("\r");
    t.wait_for("Действия");
    t.send("jj");
    t.send("\r");
    t.wait_for("Имя ветки от");
    t.send("bad..name\r");
    t.wait_for("Недопустимое имя ветки");
    for _ in 0.."bad..name".len() {
        t.send("\x7f");
    }
    t.send("topic\r");
    t.wait_for("Лог · topic");
    assert_eq!(r.git(&["rev-parse", "--abbrev-ref", "HEAD"]), "topic");
    t.send("q");
    assert!(t.wait_exit().success());
}

#[test]
fn blocked_checkout_dialog_smart_and_force() {
    let r = repo();
    r.write("f.txt", "1\n2\nlocal\n");
    let mut t = Term::spawn(&r, &[], Options::default());
    t.wait_for("Лог · main");
    t.send("k");
    t.wait_for("Ветки: other");
    t.send("\r");
    t.wait_for("Checkout other");
    t.send("\r");
    t.wait_for("Локальные изменения");
    t.wait_for("f.txt");
    t.wait_for("Smart Checkout");
    // Esc закрывает диалог без checkout.
    t.send("\x1b");
    t.wait_until("диалог закрыт", |s| {
        !s.contains("Smart Checkout")
    });
    assert_eq!(r.git(&["rev-parse", "--abbrev-ref", "HEAD"]), "main");

    t.send("\r");
    t.wait_for("Checkout other");
    t.send("\r");
    t.wait_for("Smart Checkout");
    t.send("\r");
    t.wait_for("Лог · other");
    assert_eq!(r.read("f.txt"), "one\n2\nlocal\n");

    // Force: обратно на main, изменения теряются; нужно подтверждение.
    t.send("j");
    t.wait_for("Ветки: other, main");
    t.send("\r");
    t.wait_for("Checkout main");
    t.send("\r");
    t.wait_for("Smart Checkout");
    t.send("j\r");
    t.wait_for("потеряны безвозвратно");
    // По умолчанию выбран Cancel.
    t.send("\r");
    t.wait_until("подтверждение закрыто", |s| {
        !s.contains("безвозвратно")
    });
    assert_eq!(r.git(&["rev-parse", "--abbrev-ref", "HEAD"]), "other");
    t.send("\r");
    t.wait_for("Checkout main");
    t.send("\r");
    t.wait_for("Smart Checkout");
    t.send("j\r");
    t.wait_for("безвозвратно");
    t.send("k\r");
    t.wait_for("Лог · main");
    assert_eq!(r.read("f.txt"), "1\n2\n3\n");
    t.send("q");
    assert!(t.wait_exit().success());
}
