mod common;

use common::Repo;
use common::pty::{Options, Term, find};

fn linear(n: usize) -> (Repo, Vec<String>) {
    let r = Repo::new();
    let shas = (1..=n).map(|i| r.commit(&format!("c{i:02}"))).collect();
    (r, shas)
}

#[test]
fn starts_navigates_and_restores_terminal() {
    let (r, shas) = linear(40);
    let mut t = Term::spawn(&r, &[], Options::default());
    // При старте выбран HEAD: в деталях его хеш.
    t.wait_for(&shas[39]);
    t.wait_for("q выход");
    t.send("j");
    t.wait_for(&shas[38]);
    t.send("k");
    t.wait_for(&shas[39]);
    t.send("G");
    t.wait_for(&shas[0]);
    t.send("g");
    t.wait_for(&shas[39]);
    // 30 строк: список 27 строк, полстраницы — 13.
    t.send("\x04");
    t.wait_for(&shas[39 - 13]);
    t.send("\x04");
    t.wait_for(&shas[39 - 26]);
    t.send("\x15");
    t.wait_for(&shas[39 - 13]);
    t.send("q");
    let st = t.wait_exit();
    assert!(st.success());
    let raw = t.raw();
    let enter = find(&raw, b"\x1b[?1049h").expect("вход в альтернативный экран");
    let leave = find(&raw, b"\x1b[?1049l").expect("выход из альтернативного экрана");
    assert!(enter < leave);
    assert!(
        find(&raw[leave..], b"\x1b[?25h").is_some(),
        "курсор показан"
    );
}

fn placeholder_ids(t: &Term) -> Vec<u32> {
    t.with_screen(|s| {
        let (rows, cols) = s.size();
        let mut ids = Vec::new();
        for r in 0..rows.get() {
            for c in 0..cols.get() {
                let Some(cell) = s.cell(r, c) else { continue };
                if cell.contents().starts_with('\u{10EEEE}')
                    && let vt100::Color::Rgb(a, b, d) = cell.fgcolor()
                {
                    ids.push(((a as u32) << 16) | ((b as u32) << 8) | d as u32);
                }
            }
        }
        ids.sort();
        ids.dedup();
        ids
    })
}

#[test]
fn forced_kitty_transmits_every_placed_image() {
    let r = Repo::new();
    r.commit("c1");
    r.checkout_new("f");
    r.commit("f1");
    r.checkout("main");
    r.commit("c2");
    r.merge("merge f", &["f"]);
    let mut t = Term::spawn(&r, &["--graph", "kitty"], Options::default());
    t.wait_for("merge f");
    t.wait_for("q выход");
    let ids = placeholder_ids(&t);
    assert!(
        ids.len() >= 3,
        "разные строки графа — разные картинки: {ids:?}"
    );
    let raw = t.raw();
    for id in &ids {
        let tx = format!("a=T,U=1,C=1,f=100,i={id},");
        assert!(
            find(&raw, tx.as_bytes()).is_some(),
            "нет передачи картинки {id}"
        );
    }
    t.send("q");
    assert!(t.wait_exit().success());
    // При выходе картинки удаляются.
    let raw = t.raw();
    for id in &ids {
        let del = format!("a=d,d=I,i={id}\x1b\\");
        assert!(
            find(&raw, del.as_bytes()).is_some(),
            "картинка {id} не удалена"
        );
    }
}

#[test]
fn auto_mode_uses_kitty_only_for_known_terminals() {
    let r = Repo::new();
    r.commit("c1");
    let ghostty = Options {
        kitty: true,
        env: vec![("TERM_PROGRAM".into(), "ghostty".into())],
        ..Options::default()
    };
    let mut t = Term::spawn(&r, &[], ghostty);
    t.wait_for("q выход");
    t.wait_for("c1");
    assert_eq!(placeholder_ids(&t).len(), 1);
    t.send("q");
    t.wait_exit();

    // Терминал отвечает OK, но неизвестен и не подтверждает плейсхолдеры: символьный граф.
    let unknown = Options {
        kitty: true,
        ..Options::default()
    };
    let mut t = Term::spawn(&r, &[], unknown);
    t.wait_for("q выход");
    t.wait_for("c1");
    assert!(placeholder_ids(&t).is_empty());
    assert!(t.screen().contains('●'));
    t.send("q");
    t.wait_exit();
}

#[test]
fn enter_in_split_opens_editor_on_line_and_returns() {
    let r = Repo::new();
    let old: String = (1..=20).map(|i| format!("l{i}\n")).collect();
    r.commit_files("one", &[("f.txt", &old)]);
    r.commit_files("two", &[("f.txt", &old.replace("l7\n", "L7\n"))]);
    let out = r.home.join("editor-args");
    let script = r.home.join("editor.sh");
    std::fs::write(
        &script,
        format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n", out.display()),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let opts = Options {
        env: vec![("GITEA_EDITOR".into(), script.display().to_string())],
        ..Options::default()
    };
    let mut t = Term::spawn(&r, &[], opts);
    t.wait_for("q выход");
    t.wait_for("f.txt");
    t.send(" ");
    t.wait_for("l/h раскрыть");
    t.send(" ");
    t.wait_for("Enter nvim");
    t.wait_for("L7");
    t.send("\r");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !out.exists() {
        assert!(std::time::Instant::now() < deadline, "редактор не запущен");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    std::thread::sleep(std::time::Duration::from_millis(100));
    let args = std::fs::read_to_string(&out).unwrap();
    let path = r.path().join("f.txt");
    assert_eq!(args, format!("+7\n--\n{}\n", path.display()));
    // После редактора gitea снова на экране.
    t.wait_for("Enter nvim");
    t.send("q");
    t.wait_for("Пробел открыть");
    t.send("q");
    t.wait_for("q выход");
    t.send("q");
    assert!(t.wait_exit().success());
}

/// Высота PNG из передачи `i=<id>` (заголовок IHDR).
fn png_height(raw: &[u8], id: u32) -> Option<u32> {
    use base64::Engine as _;
    let key = format!(",i={id},");
    let at = find(raw, key.as_bytes())?;
    let start = at + raw[at..].iter().position(|&b| b == b';')? + 1;
    let end = start + find(&raw[start..], b"\x1b\\")?;
    let head = &raw[start..end.min(start + 64)];
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&head[..head.len() / 4 * 4])
        .ok()?;
    Some(u32::from_be_bytes(bytes[20..24].try_into().ok()?))
}

#[test]
fn font_change_reprobes_cell_and_retransmits() {
    let r = Repo::new();
    r.commit("c1");
    r.checkout_new("f");
    r.commit("f1");
    r.checkout("main");
    r.merge("merge f", &["f"]);
    let mut t = Term::spawn(&r, &["--graph", "kitty"], Options::default());
    t.wait_for("merge f");
    t.wait_for("q выход");
    let before = placeholder_ids(&t);
    assert_eq!(png_height(&t.raw(), before[0]), Some(16));
    let mark = t.raw().len();
    // Шрифт вдвое крупнее: пикселей столько же, клеток вдвое меньше.
    *t.cell.lock().unwrap() = (16, 32);
    t.resize(60, 15, 120 * 8, 30 * 16);
    t.wait_until(
        "перерисовка с новыми картинками",
        |_| {
            let ids = placeholder_ids(&t);
            !ids.is_empty() && ids.iter().all(|id| !before.contains(id))
        },
    );
    let raw = t.raw();
    let after = placeholder_ids(&t);
    for id in &before {
        let del = format!("a=d,d=I,i={id}\x1b\\");
        assert!(
            find(&raw[mark..], del.as_bytes()).is_some(),
            "старая картинка {id} не удалена"
        );
    }
    assert_eq!(png_height(&raw[mark..], after[0]), Some(32));
    t.send("q");
    assert!(t.wait_exit().success());
}
