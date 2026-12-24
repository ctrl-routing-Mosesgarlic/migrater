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
| 01 | Bootstrap the workspace and its checks | done | R11 gate @ 5143cdf | xtask forbid/boundaries/ledger/contracts, ADRs 0001-0020, CI workflows |
| 02 | Capture existing behaviour as fixtures | done | R11 gate @ 5143cdf | fixtures/java-forge, fixtures/regressions, contracts (22) |
| 03 | Prove the Cargo entry point | done | R11 gate @ 5143cdf | install::cargo_dispatches_the_installed_binary, cli parse cases, tests/cmd |
| 04 | Resolve a project consistently | done | R11 gate @ 5143cdf | tests/config.rs (2), config::resolve (4), cli redaction and exit 7 |
| 05 | Offline initialisation and generation | done | R11 gate @ 5143cdf | cli::two_migrations_made_in_one_second_get_distinct_versions, developer contract |
| 06 | Public domain model | done | R11 gate @ 5143cdf | version, name, batch, run, checksum unit tests |
| 07 | Schema builder | done | R11 gate @ 5143cdf | validate::every_incompatible_pair_is_rejected, const_and_runtime_bounds_build_the_same_operation, ui/fail/varchar_zero |
| 08 | Standalone definitions | done | R11 gate @ 5143cdf | tests/sources.rs (4), source::sql, lifecycle::builder_macro_and_toml_agree |
| 09 | Reproducible identity | in-progress | cargo test -p migrater-core --test checksum | checksum (3, proptest); needs the same checksum on Linux, macOS and Windows CI |
| 10 | Deterministic planning | done | R11 gate @ 5143cdf | tests/planning.rs (7, proptest) |
| 11 | Typestate | done | R11 gate @ 5143cdf | ui/fail: execute_before_plan, plan_runs_once, forged_state |
| 12 | Asynchronous driver boundary | in-progress | ui/fail/tx_outlives_session (E0597); every driver behind generic and dyn traits | tx_outlives_session, services suite; needs a cancellation test that leaves no lock |
| 13 | SQLite and bookkeeping | done | R11 gate @ 5143cdf | migrater-sql tests/sqlite.rs (4), services sqlite suite |
| 14 | Read-only CLI workflows | in-progress | services::*::reads_create_nothing; cli developer contract | reads_create_nothing (5 backends), D1 read table; needs read-only-file and edited-file CLI cases |
| 15 | Atomic apply | in-progress | services::*::competing_runners_apply_once, the_lock_is_free_after_a_failure | services (5 backends); needs a mid-run cancel test |
| 16 | Rollback and refresh | in-progress | services::*::rollback_refuses_unsafe_plans; planning tests | rollback cases; needs three-batch --steps 2 and a failing down |
| 17 | Guarded fresh | in-progress | services::*::fresh_drops_only_managed_objects; cli guard exits | fresh cases, cli exit 6; needs a failed transactional fresh that restores data |
| 18 | Recoverable non-transactional execution | in-progress | services::*::an_interrupted_statement_blocks_until_recover (crash by abort) | crash injection on 5 backends; needs crash points before the statement and around journal writes |
| 19 | PostgreSQL | in-progress | services suite + tests/postgres.rs on PostgreSQL 17.11 (15, 16, 18, 19 in CI only) | D8 concurrent index regression, indisvalid, schema, lock; needs CI on PostgreSQL 15, 16, 18 and 19 |
| 20 | MySQL | in-progress | services suite + tests/mysql.rs on MySQL 8.4.11 (9.x in CI only) | implicit-commit report, GET_LOCK contention; needs CI on MySQL 9.x |
| 21 | Document operations and MongoDB | in-progress | services suite + tests/mongodb.rs on MongoDB 8.3.13 replica set and standalone; ADR 0019 | lease takeover and contention, idempotent commands; needs explicit SQL-refusal and transaction-restriction cases |
| 22 | Feature isolation | done | R11 gate @ 5143cdf | tests/features.rs; cargo hack powerset |
| 23 | Native migrations without macros | in-progress | manual: init --format rust, make:migration --format rust, cargo db migrate via runner; depth table rows | launcher::frames_must_come_in_order, runner::args, cli::a_launcher_inside_a_runner_refuses; needs prebuilt-runner and application-workspace cases |
| 24 | Derive | done | R11 gate @ 5143cdf | ui/pass/derive.rs, ui/fail cases |
| 25 | Attribute macro | done | R11 gate @ 5143cdf | ui/pass/attribute.rs, derive_and_attribute, helper_above_derive |
| 26 | Schema macro | done | R11 gate @ 5143cdf | ui/pass/schema.rs, schema_duplicate_column, lifecycle equivalence |
| 27 | Declarative registration | in-progress | registry_file tests; ui/pass/schema.rs (empty registry) | registry_file::hand_written_code_outside_the_markers_survives_byte_for_byte; needs the mixed fixture run in CI |
| 28 | Seeders | in-progress | cli developer contract (seed, rerun skip, fresh --seed); fixtures::toml_only_applies_and_seeds | seed cases; needs a seed failure after migrations commit |
| 29 | Reporting and failure handling | in-progress | report v1 JSON output; generated exit.rs | needs per-kind exit tests; needs a test per FailureKind exit code |
| 30 | Adoption | in-progress | fixtures projects; baseline implemented | needs examples and baseline tests; needs baseline tests |
| 31 | Compatibility suite | in-progress | CI workflows written | needs green CI; needs green CI across the matrix |
| 32 | Package and release | in-progress | release workflow and xtask release preflight written | needs dry-run publish; needs a dry-run publish and first release |

## Local environment, 2026-12-18

- Rust 1.99.1 and Cargo 1.99.0 from Nix (no rustup); `rust-toolchain.toml` pins 1.100.1 for CI.
- Servers for the service suites: PostgreSQL 17.11, MySQL 8.4.11, MongoDB 8.3.13 (replica set and standalone), started by `cargo xtask services up`.
- Gate tools from Nix: cargo-nextest 0.9.149, cargo-hack 0.6.46, cargo-deny 0.20.2 (CI pins the versions in `.config/tools.toml`).

## Verified so far

- Contract suite (`crates/migrater-testkit/tests/services.rs`): 45 cases passed with `CI=true` on SQLite, PostgreSQL 17.11, MySQL 8.4.11 and MongoDB 8.3.13 (replica set and standalone); an unset URL fails the suite in CI.
- MongoDB refused the guide's single-call lease (`$expr` in an upsert, code 224); ADR 0019 amends D15.
- `cargo install` into a clean root installs exactly one binary, `cargo-db`; Cargo dispatches `cargo db` from a directory without `Cargo.toml`; `cargo mg` is "no such command".
- Native runner: a Rust migration and a TOML file planned together through `cargo db`; the launcher refuses inside a runner (exit 7) and a runner refuses depth 2 (exit 7).
- Full R11 gate @ 5143cdf: fmt, clippy -D warnings, nextest 154/154 (CI=true, every service suite), doctests, cargo hack powerset depth 2, cargo deny (advisories, bans, licences, sources), xtask forbid/boundaries/ledger/contracts.
- cargo deny flagged `humantime` (via trycmd 1.2.1) as unmaintained; trycmd was replaced by an in-house runner for `tests/cmd`.
