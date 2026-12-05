# gitea — заметки для разработки

Терминальная git-утилита (Rust + ratatui). Требования: `REQUIREMENTS.md`.

## Проверка

```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

- Снимки (insta): `INSTA_UPDATE=always cargo test`, затем просмотр изменений в `git diff`
  (`cargo-insta` не установлен).
- Установка: `cargo install --path .` (бинарник попадает в `~/.cargo/bin`).

## Служебные команды и переменные

- `gitea debug layout [--max N]` — символьный граф и темы.
- `gitea debug graph-png --start S --rows N --cell 16x34 --zoom 4 -o tmp/x.png` — PNG
  со строками графа, сложенными друг под другом (проверка стыков и геометрии).
- `gitea debug graph-demo [--rows N] [--keep]` — граф Kitty-плейсхолдерами прямо в терминал.
- `-C <dir>` — каталог репозитория; `--graph auto|kitty|text` или `GITEA_GRAPH`.
- `GITEA_LOG=<файл>` — отладочный лог (`dlog!`), `GITEA_EDITOR` — редактор вместо nvim.
- `tmp/` в `.gitignore`: туда кладутся фикстуры и PNG для ручной проверки.

## Тесты

- `tests/common/mod.rs` — репозитории-фикстуры: настоящий git во временной папке,
  фиксированные даты (`GIT_*_DATE`), изолированный конфиг (`GIT_CONFIG_GLOBAL`, `HOME`, `TZ=UTC`).
  `Repo::gitea()` даёт `git::Git` с тем же окружением.
- `tests/common/pty.rs` — запуск бинарника в PTY (portable-pty + vt100); заглушка терминала
  отвечает на DA1, `CSI 16 t`, OSC 11 и по желанию на kitty `a=q`.
- UI-снимки — через `TestBackend` (`App::load_sync`, `App::settle` ждут фоновую работу).
- Ручной прогон: `tmux new-session -d -x 140 -y 30 '…gitea'`, `tmux send-keys`,
  `tmux capture-pane -p` (в shell нужен `LANG=en_US.UTF-8`, иначе вывод пустой).

## Зависимости

- Новые версии крейтов брать не моложе 7 дней. После `cargo add`/`cargo update`
  проверить даты в `Cargo.lock` (crates.io API `/api/v1/crates/<name>/<version>`)
  и откатить слишком свежие через `cargo update -p <name> --precise <version>`.
  Исключение: `pin-project-lite 0.2.19` — все более старые версии отозваны.
- syntect собирается с движком Oniguruma (`regex-onig`), нужен clang.

## Соглашения

- Все неинтерактивные вызовы git идут через `git::Git::command()` / `run()`:
  `LC_ALL=C`, `GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0`, `--no-pager`.
  Интерактивные (`git commit` с редактором) — через `interactive_command()`.
- Один поток UI; фоновая работа — `worker::Worker` («последний запрос побеждает»).
- Kitty-картинки: байты передачи пишутся внутри `terminal.draw` до диффа ratatui;
  `Terminal::clear` не использовать (запрашивает позицию курсора) — `Session::full_redraw`.
- Сообщения пользователю — по-русски, названия действий — по-английски.
