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

## Зависимости

- Новые версии крейтов брать не моложе 7 дней. После `cargo add`/`cargo update`
  проверить даты в `Cargo.lock` (crates.io API `/api/v1/crates/<name>/<version>`)
  и откатить слишком свежие через `cargo update -p <name> --precise <version>`.
- syntect собирается с движком Oniguruma (`regex-onig`), нужен clang.

## Соглашения

- Все неинтерактивные вызовы git идут через `git::Git::command()` / `run()`:
  `LC_ALL=C`, `GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0`, `--no-pager`.
- Сообщения пользователю — по-русски, названия действий — по-английски.
