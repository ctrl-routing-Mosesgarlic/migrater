# Migrater implementation ledger

The [ordered checklist](../MIGRATER_IMPLEMENTATION_GUIDE.md#15-ordered-build-checklist-0132) (revision 2) defines the work. R2: a row is `done` only with the passing R11 gate and the commit that finished it. [ADR 0014](../adr/0014-contract-bootstrap.md) records the bootstrap exception; the [regression map](../../contracts/README.md) names the permanent regression tests.

| Unit | Scope | Status | Evidence | Tests added |
|---|---|---|---|---|
| crate: migrater-schema | crates/migrater-schema | in-progress | cargo test --workspace --all-features @ 0607d0b | validate, canonical::every_modifier_changes_the_encoding, types::names_round_trip, doctests |
| crate: migrater-core | crates/migrater-core | in-progress | cargo test --workspace --all-features @ 0607d0b | config::resolve (4), planning (7), checksum (3), sources (4), guard, secret, version, run |
| crate: migrater-macros | crates/migrater-macros | in-progress | cargo test --workspace --all-features @ 0607d0b | meta::names_follow_the_type, lifecycle macro cases |
| crate: migrater-sql | crates/migrater-sql | in-progress | cargo test --workspace --all-features @ 0607d0b | render::split, render::mysql, sqlite::rebuild |
| crate: migrater-nosql | crates/migrater-nosql | in-progress | cargo build --workspace --all-features | mongodb::render::index_keys_keep_their_order |
| crate: migrater | crates/migrater | in-progress | cargo test --workspace --all-features @ 0607d0b | lifecycle (15), doctests |
| crate: migrater-cli | crates/migrater-cli | in-progress | cargo test --workspace --all-features @ 0607d0b | args (2), templates |
| crate: migrater-testkit | crates/migrater-testkit | in-progress | cargo xtask contracts | formats, lifecycle, safety (22 contract cases) |
| crate: xtask | crates/xtask | in-progress | cargo xtask forbid boundaries ledger contracts | forbid, boundaries, ledger, contracts |
| 01 | Bootstrap the workspace and its checks | in-progress | slice unpacked @ af1c9e7; xtask forbid/boundaries/ledger/contracts pass | xtask checks, 19 slice tests |
| 02 | Capture existing behaviour as fixtures | in-progress | cargo xtask contracts | [Investigation cases](../../contracts/README.md) |
| 03 | Prove the Cargo entry point | in-progress | manual `cargo db` runs from a directory without Cargo.toml | args::the_injected_word_is_removed_once |
| 04 | Resolve a project consistently | in-progress | cargo test -p migrater-core | config::resolve::* |
| 05 | Offline initialisation and generation | in-progress | manual developer contract on SQLite | templates::generated_files_are_drafts_that_load |
| 06 | Public domain model | in-progress | cargo test -p migrater-core | version, name, run, checksum |
| 07 | Schema builder | in-progress | cargo test -p migrater-schema | canonical, validate |
| 08 | Standalone definitions | in-progress | cargo test -p migrater-core --test sources | sources (4), source::sql |
| 09 | Reproducible identity | in-progress | cargo test -p migrater-core --test checksum | checksum (3, proptest) |
| 10 | Deterministic planning | in-progress | cargo test -p migrater-core --test planning | planning (7, proptest) |
| 11 | Typestate | in-progress | lifecycle tests | needs trybuild cases |
| 12 | Asynchronous driver boundary | in-progress | every driver builds through generic and dyn traits | needs compile-fail and cancellation tests |
| 13 | SQLite and bookkeeping | in-progress | lifecycle (15) on SQLite | needs D5 cascade regression test |
| 14 | Read-only CLI workflows | in-progress | manual developer contract on SQLite | needs CLI tests and D1 matrix |
| 15 | Atomic apply | in-progress | lifecycle::failure_leaves_nothing_behind, competing_runners_apply_once | needs process-level concurrency test |
| 16 | Rollback and refresh | in-progress | planning::rollback_uses_recorded_order_and_refuses_unsafe_plans; manual CLI runs | needs CLI tests |
| 17 | Guarded fresh | in-progress | engine::fresh tests; manual CLI refusal (exit 6) | needs installed-binary guard tests |
| 18 | Recoverable non-transactional execution | in-progress | engine implemented | needs crash-injection tests |
| 19 | PostgreSQL | in-progress | manual migrate, rollback, fresh on PostgreSQL 17.11 | needs service suite |
| 20 | MySQL | in-progress | driver builds; MySQL 8.4.11 available locally | needs service suite |
| 21 | Document operations and MongoDB | in-progress | driver builds; MongoDB 8.3.13 available locally | needs service suite (replica set, standalone) |
| 22 | Feature isolation | in-progress | per-backend features in migrater and migrater-sql | needs cargo hack and exit 7 test |
| 23 | Native migrations without macros | absent | — | — |
| 24 | Derive | in-progress | lifecycle macro cases | needs trybuild |
| 25 | Attribute macro | in-progress | lifecycle macro cases | needs trybuild |
| 26 | Schema macro | in-progress | builder_macro_and_toml_agree | needs trybuild |
| 27 | Declarative registration | in-progress | register_migrations! doctest | needs registry-file generator (item 23) |
| 28 | Seeders | in-progress | manual seed and rerun on SQLite | needs tests |
| 29 | Reporting and failure handling | in-progress | report v1 JSON output; generated exit.rs | needs per-kind exit tests |
| 30 | Adoption | in-progress | baseline implemented | needs examples and tests |
| 31 | Compatibility suite | in-progress | CI workflows written | needs green CI |
| 32 | Package and release | in-progress | release workflow and xtask release preflight written | needs dry-run publish |

## Local environment, 2026-12-18

- Rust 1.99.1 and Cargo 1.99.0 from Nix (no rustup); `rust-toolchain.toml` pins 1.100.1 for CI.
- Servers for the service suites: PostgreSQL 17.11, MySQL 8.4.11, MongoDB 8.3.13 (replica set and standalone), started by `cargo xtask services up`.
- Gate tools from Nix: cargo-nextest 0.9.149, cargo-hack 0.6.46, cargo-deny 0.20.2 (CI pins the versions in `.config/tools.toml`).

## Verified so far

- Developer contract (§15) on SQLite through the built `cargo db`: init, draft refusal (exit 3), validate, dry run, migrate, idempotent rerun, status JSON, inspect, seed and rerun skip, rollback, refresh, fresh refusing an unmanaged table, fresh refusing an unset environment (exit 6).
- On PostgreSQL 17.11 through `cargo db`: transactional migration plus journaled `CREATE INDEX CONCURRENTLY`, rollback, fresh, JSON report; a planted password appeared in no output.
