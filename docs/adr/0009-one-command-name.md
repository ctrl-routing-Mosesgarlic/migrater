# 0009. One command name, `cargo db`; no `cargo mg`

Status: accepted. Date: 2026-12-18. Rules: C1.

## Decision

`migrater-cli` installs exactly one binary, `cargo-db`. Cargo runs `cargo db migrate` as `cargo-db db migrate`; the parser removes exactly one leading `db`, so `cargo-db migrate` works and `cargo-db db db migrate` is rejected. Help shows `cargo db <COMMAND>`.

## Consequences

One name to document, test and support. The install test checks that no `cargo-mg` is installed.

## Sources

- https://doc.rust-lang.org/cargo/reference/external-tools.html#custom-subcommands (2026-12-18)
