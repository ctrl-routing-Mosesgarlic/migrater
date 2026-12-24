# Migrater implementation ledger

The [ordered checklist](../MIGRATER_IMPLEMENTATION_GUIDE.md#15-ordered-build-checklist-0132) (revision 2) defines the work. R2: a row is `done` only with the passing R11 gate and the commit that finished it. [ADR 0014](../adr/0014-contract-bootstrap.md) records the bootstrap exception; the [regression map](../../contracts/README.md) names the permanent regression tests.

| Unit | Scope | Status | Evidence | Tests added |
|---|---|---|---|---|
| crate: migrater-schema | crates/migrater-schema | in-progress | cargo test --workspace --all-features @ 1096e1f | validate, canonical, types, doctests |
| crate: migrater-core | crates/migrater-core | in-progress | cargo test -p migrater-core @ 1096e1f | config (4), planning (7), checksum (3), sources (4), fresh, guard, secret, version, run |
| crate: migrater-macros | crates/migrater-macros | in-progress | cargo test -p migrater-macros --test ui | ui: 3 pass, 12 compile-fail cases pinned |
| crate: migrater-sql | crates/migrater-sql | in-progress | CI=true cargo test -p migrater-sql --all-features (SQLite, PostgreSQL 17.11, MySQL 8.4.11) | tests/sqlite.rs (4), tests/postgres.rs (3), tests/mysql.rs (2) |
| crate: migrater-nosql | crates/migrater-nosql | in-progress | CI=true cargo test -p migrater-nosql --all-features (MongoDB 8.3.13) | tests/mongodb.rs, render::index_keys_keep_their_order |
| crate: migrater | crates/migrater | in-progress | cargo test -p migrater --all-features; --no-default-features --features macros | lifecycle (15), features, runner::args, doctests |
| crate: migrater-cli | crates/migrater-cli | in-progress | cargo test -p migrater-cli (cli, install) | cli (6), trycmd (3), install, launcher, registry_file, templates |
| crate: migrater-testkit | crates/migrater-testkit | in-progress | CI=true cargo test -p migrater-testkit --test services: 45 passed @ 1096e1f | services (45), fixtures (3), contracts (22), fsdiff |
| crate: xtask | crates/xtask | in-progress | cargo xtask forbid boundaries ledger contracts | forbid, boundaries, ledger, contracts |
| 01 | Bootstrap the workspace and its checks | in-progress | slice unpacked @ af1c9e7; xtask forbid/boundaries/ledger/contracts pass | xtask checks, 19 slice tests |
| 02 | Capture existing behaviour as fixtures | in-progress | cargo xtask contracts | [Investigation cases](../../contracts/README.md) |
| 03 | Prove the Cargo entry point | in-progress | tests/install.rs: cargo install into a clean root, real cargo dispatch from a directory without Cargo.toml | install::cargo_dispatches_the_installed_binary, cli::the_one_command_parses_like_cargo_runs_it, trycmd |
| 04 | Resolve a project consistently | in-progress | cargo test -p migrater-core; cli::a_missing_configuration_is_exit_7_on_stderr | config::resolve::*, cli::a_planted_password_appears_in_no_output |
| 05 | Offline initialisation and generation | in-progress | cli::the_developer_contract_runs_on_sqlite | templates, cli developer contract |
| 06 | Public domain model | in-progress | cargo test -p migrater-core | version, name, run, checksum |
| 07 | Schema builder | in-progress | cargo test -p migrater-schema | canonical, validate |
| 08 | Standalone definitions | in-progress | cargo test -p migrater-core --test sources | sources (4), source::sql |
| 09 | Reproducible identity | in-progress | cargo test -p migrater-core --test checksum | checksum (3, proptest) |
| 10 | Deterministic planning | in-progress | cargo test -p migrater-core --test planning | planning (7, proptest) |
| 11 | Typestate | in-progress | cargo test -p migrater-macros --test ui | ui/fail: execute_before_plan, plan_runs_once, forged_state |
| 12 | Asynchronous driver boundary | in-progress | ui/fail/tx_outlives_session (E0597); every driver behind generic and dyn traits | tx_outlives_session, services suite |
| 13 | SQLite and bookkeeping | in-progress | tests/sqlite.rs on bundled SQLite | read table, WAL, D5 cascade + sequence, unique indexes |
| 14 | Read-only CLI workflows | in-progress | services::*::reads_create_nothing; cli developer contract | reads_create_nothing (5 backends), D1 read table |
| 15 | Atomic apply | in-progress | services::*::competing_runners_apply_once, the_lock_is_free_after_a_failure | services (5 backends) |
| 16 | Rollback and refresh | in-progress | services::*::rollback_refuses_unsafe_plans; planning tests | rollback cases |
| 17 | Guarded fresh | in-progress | services::*::fresh_drops_only_managed_objects; cli guard exits | fresh cases, cli exit 6 |
| 18 | Recoverable non-transactional execution | in-progress | services::*::an_interrupted_statement_blocks_until_recover (crash by abort) | crash injection on 5 backends |
| 19 | PostgreSQL | in-progress | services suite + tests/postgres.rs on PostgreSQL 17.11 (15, 16, 18, 19 in CI only) | D8 concurrent index regression, indisvalid, schema, lock |
| 20 | MySQL | in-progress | services suite + tests/mysql.rs on MySQL 8.4.11 (9.x in CI only) | implicit-commit report, GET_LOCK contention |
| 21 | Document operations and MongoDB | in-progress | services suite + tests/mongodb.rs on MongoDB 8.3.13 replica set and standalone; ADR 0019 | lease takeover and contention, idempotent commands |
| 22 | Feature isolation | in-progress | tests/features.rs with all features and with macros only | features |
| 23 | Native migrations without macros | in-progress | manual: init --format rust, make:migration --format rust, cargo db migrate via runner; depth table rows | launcher::frames_must_come_in_order, runner::args, cli::a_launcher_inside_a_runner_refuses |
| 24 | Derive | in-progress | ui/pass/derive.rs, ui/fail/* | derive cases |
| 25 | Attribute macro | in-progress | ui/pass/attribute.rs, derive_and_attribute, helper_above_derive | attribute cases |
| 26 | Schema macro | in-progress | ui/pass/schema.rs, schema_duplicate_column, varchar_zero | schema! cases |
| 27 | Declarative registration | in-progress | registry_file tests; ui/pass/schema.rs (empty registry) | registry_file::hand_written_code_outside_the_markers_survives_byte_for_byte |
| 28 | Seeders | in-progress | cli developer contract (seed, rerun skip, fresh --seed); fixtures::toml_only_applies_and_seeds | seed cases |
| 29 | Reporting and failure handling | in-progress | report v1 JSON output; generated exit.rs | needs per-kind exit tests |
| 30 | Adoption | in-progress | fixtures projects; baseline implemented | needs examples and baseline tests |
| 31 | Compatibility suite | in-progress | CI workflows written | needs green CI |
| 32 | Package and release | in-progress | release workflow and xtask release preflight written | needs dry-run publish |

## Local environment, 2026-12-18

- Rust 1.99.1 and Cargo 1.99.0 from Nix (no rustup); `rust-toolchain.toml` pins 1.100.1 for CI.
- Servers for the service suites: PostgreSQL 17.11, MySQL 8.4.11, MongoDB 8.3.13 (replica set and standalone), started by `cargo xtask services up`.
- Gate tools from Nix: cargo-nextest 0.9.149, cargo-hack 0.6.46, cargo-deny 0.20.2 (CI pins the versions in `.config/tools.toml`).

## Verified so far

- Contract suite (`crates/migrater-testkit/tests/services.rs`): 45 cases passed with `CI=true` on SQLite, PostgreSQL 17.11, MySQL 8.4.11 and MongoDB 8.3.13 (replica set and standalone); an unset URL fails the suite in CI.
- MongoDB refused the guide's single-call lease (`$expr` in an upsert, code 224); ADR 0019 amends D15.
- `cargo install` into a clean root installs exactly one binary, `cargo-db`; Cargo dispatches `cargo db` from a directory without `Cargo.toml`; `cargo mg` is "no such command".
- Native runner: a Rust migration and a TOML file planned together through `cargo db`; the launcher refuses inside a runner (exit 7) and a runner refuses depth 2 (exit 7).
- Remaining for done rows: the examples, the full R11 gate (nextest, cargo hack, cargo deny), green CI, and the packaging dry run.
