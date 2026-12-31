# tinyasr, by Telegram

Sources of <https://github.com/dkaraush/tinyasr>, commit
`c2e03f26442ab2e4b9e14c3919a85eede2f86d84` (2026-12-29), Apache License 2.0 (`LICENSE`).

- The repository weighs more than 1 GB, models included: too much for a git dependency of Cargo.
- The `0.1.0` of crates.io is older than the change of license: it is under GPL-3.0-or-later. Do
  not depend on it.
- Changed here: `Cargo.toml` (no static library, no profile), and the first line of `src/lib.rs`,
  which silences the lints. The rest is untouched, and must stay so: to update, copy `src/` again.
