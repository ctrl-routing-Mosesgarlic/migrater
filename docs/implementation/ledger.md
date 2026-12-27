# Migrater implementation ledger

The [ordered checklist](../MIGRATER_IMPLEMENTATION_GUIDE.md#15-ordered-build-checklist-0132) (revision 2) defines the work. R2: a row is `done` only with the passing R11 gate and the commit that finished it. [ADR 0014](../adr/0014-contract-bootstrap.md) records the bootstrap exception; the [regression map](../../contracts/README.md) names the permanent regression tests. The [audit of 2026-12-25](audit-2026-12-25.md) says what was checked and changed in each row. [What only the owner can do](OWNER_TODO.md) lists the steps left for the owner.

| Unit | Scope | Status | Evidence | Tests added |
|---|---|---|---|---|
| crate: migrater-schema | crates/migrater-schema | done | R11 gate @ e07f829 | validate, canonical, types, doctests |
| crate: migrater-core | crates/migrater-core | done | R11 gate @ cdeb169 and CI on it | config, planning, checksum, sources, fresh, guard, secret, version, run |
| crate: migrater-macros | crates/migrater-macros | done | R11 gate @ e07f829 | ui: 3 pass, 16 compile-fail cases pinned |
| crate: migrater-sql | crates/migrater-sql | done | R11 gate @ cdeb169 and CI on it | sqlite (8), postgres (3), mysql (2), dispatch, splitter |
| crate: migrater-nosql | crates/migrater-nosql | done | R11 gate @ cdeb169 and CI on it | tests/mongodb.rs, render::index_keys_keep_their_order |
| crate: migrater | crates/migrater | done | R11 gate @ e07f829 | lifecycle (16), features (2), runner::args, doctests |
| crate: migrater-cli | crates/migrater-cli | in-progress | R11 gate @ e07f829; item 32 waits for the first release | cli (18), native (3), services (2), install, launcher, registry_file, templates |
| crate: migrater-testkit | crates/migrater-testkit | done | R11 gate @ cdeb169 and CI on it | services (103), fixtures (3), contracts (22), fsdiff |
| crate: xtask | crates/xtask | in-progress | R11 gate @ e07f829; `release preflight` waits for item 32 | forbid, boundaries, ledger, contracts |
| 01 | Bootstrap the workspace and its checks | done | R11 gate @ e07f829 on a clean checkout | xtask forbid/boundaries/ledger/contracts, ADRs 0001-0022, CI workflows |
| 02 | Capture existing behaviour as fixtures | done | R11 gate @ e07f829 | fixtures/java-forge, fixtures/regressions, contracts (22) |
| 03 | Prove the Cargo entry point | done | R11 gate @ e07f829 | install::cargo_dispatches_the_installed_binary, cli parse cases, tests/cmd |
| 04 | Resolve a project consistently | done | R11 gate @ e07f829 | tests/config.rs (2), config::resolve (4), cli redaction and exit 7 |
| 05 | Offline initialisation and generation | done | R11 gate @ e07f829 | cli: a_finished_draft_plans_and_applies, two_migrations_made_in_one_second_get_distinct_versions, developer contract |
| 06 | Public domain model | done | R11 gate @ e07f829 | version, name, batch, run, checksum unit tests |
| 07 | Schema builder | done | R11 gate @ e07f829 | validate::every_incompatible_pair_is_rejected, const_and_runtime_bounds_build_the_same_operation, ui/fail/varchar_zero |
| 08 | Standalone definitions | done | R11 gate @ e07f829 | tests/sources.rs (4), source::sql, lifecycle::builder_macro_and_toml_agree |
| 09 | Reproducible identity | done | R11 gate @ cdeb169; CI [platforms](https://github.com/ctrl-routing-Mosesgarlic/migrater/actions/runs/51753088692) green on Linux, macOS and Windows | checksum::the_checksum_is_the_same_on_every_platform and three more |
| 10 | Deterministic planning | done | R11 gate @ e07f829 | tests/planning.rs (7, proptest) |
| 11 | Typestate | done | R11 gate @ e07f829 | ui/fail: execute_before_plan, plan_runs_once, forged_state |
| 12 | Asynchronous driver boundary | done | R11 gate @ e07f829 | dispatch::generic_and_dynamic_dispatch_pass_one_contract, ui/fail/tx_outlives_session, services::*::cancellation_stops_at_a_safe_point_and_frees_the_lock, the_lock_is_free_after_a_failure |
| 13 | SQLite and bookkeeping | done | R11 gate @ e07f829 | sqlite::two_rebuilds_of_one_table_keep_both_changes, a_trigger_body_is_one_statement and six more; services sqlite suite |
| 14 | Read-only CLI workflows | done | R11 gate @ e07f829 | cli: read_only_files_stay_untouched_and_edits_are_refused, a_read_that_would_create_files_is_refused_with_exit_8; services reads_create_nothing |
| 15 | Atomic apply | done | R11 gate @ e07f829 | cli::two_competing_processes_apply_once, sqlite::a_database_locked_by_someone_else_is_contention, services: competing_runners_apply_once, cancellation case |
| 16 | Rollback and refresh | done | R11 gate @ e07f829 | sqlite::a_rollback_respects_foreign_keys, services::*::rollback_spans_batches_and_a_failing_down_changes_nothing, rollback_refuses_unsafe_plans, one_handle_runs_many_times |
| 17 | Guarded fresh | done | R11 gate @ e07f829 | install (every guard through the installed binary), services: sqlite_a_failed_fresh_keeps_the_data, fresh_drops_only_managed_objects |
| 18 | Recoverable non-transactional execution | done | R11 gate @ e07f829 | services::*: an_interrupted_statement_blocks_until_recover, a_crash_before_the_statement_is_resumed, a_crash_outside_the_journal_needs_no_recovery, a_failed_resume_can_be_resumed |
| 19 | PostgreSQL | done | R11 gate @ cdeb169; CI [services](https://github.com/ctrl-routing-Mosesgarlic/migrater/actions/runs/51753088547) green on PostgreSQL 15, 16, 17, 18 and 19 | services::postgres (20), postgres (3), cli services::a_killed_postgres_session_exits_5 |
| 20 | MySQL | done | R11 gate @ cdeb169; CI [services](https://github.com/ctrl-routing-Mosesgarlic/migrater/actions/runs/51753088547) green on MySQL 8.4 and 9 | services::mysql (19, with column_references_are_enforced and an_interrupted_fresh_is_finished_by_the_next), mysql (2), cli services::a_killed_mysql_session_exits_5 |
| 21 | Document operations and MongoDB | done | R11 gate @ cdeb169; CI [services](https://github.com/ctrl-routing-Mosesgarlic/migrater/actions/runs/51753088547) green on a replica set and a standalone server | services: both MongoDB suites, lease cases, mongodb_document_seeders_run_once, mongodb_refuses_sql_and_required_transactions_before_writing |
| 22 | Feature isolation | done | R11 gate @ e07f829 | features (2, with a_feature_builds_only_its_own_driver), native::a_native_project_runs_and_names_a_missing_feature, cargo hack powerset |
| 23 | Native migrations without macros | done | R11 gate @ e07f829 | native (3, with a_prebuilt_runner_needs_no_cargo), cli::a_standalone_project_runs_without_a_compiler, launcher cases |
| 24 | Derive | done | R11 gate @ e07f829 | ui/pass/derive.rs, ui/fail cases |
| 25 | Attribute macro | done | R11 gate @ e07f829 | ui/pass/attribute.rs, derive_and_attribute, helper_above_derive |
| 26 | Schema macro | done | R11 gate @ e07f829 | lifecycle::the_schema_macro_covers_every_type_and_modifier, builder_macro_and_toml_agree, five schema! diagnostics |
| 27 | Declarative registration | done | R11 gate @ e07f829 | native::a_mixed_project_plans_rust_toml_and_sql_together, ui/pass/schema.rs, registry_file |
| 28 | Seeders | done | R11 gate @ e07f829 | cli: seeders_run_again_only_when_asked, a_seed_failure_after_migrations_keeps_the_migrations; services::mongodb_document_seeders_run_once |
| 29 | Reporting and failure handling | done | R11 gate @ e07f829 | services::*: a_lost_connection_is_an_ambiguous_outcome, an_unreachable_server_is_a_database_error, an_observer_cannot_change_the_outcome; cli: an_unreachable_server_exits_1, services (2), each_exit_code_comes_from_its_failure |
| 30 | Adoption | done | R11 gate @ e07f829 | examples (4), docs/user/java-translation.md, cli::baseline_adopts_only_what_it_verified |
| 31 | Compatibility suite | done | R11 gate @ cdeb169; CI [ci](https://github.com/ctrl-routing-Mosesgarlic/migrater/actions/runs/51753088546), [msrv](https://github.com/ctrl-routing-Mosesgarlic/migrater/actions/runs/51753088598), [services](https://github.com/ctrl-routing-Mosesgarlic/migrater/actions/runs/51753088547) and [platforms](https://github.com/ctrl-routing-Mosesgarlic/migrater/actions/runs/51753088692) all green | all 14 jobs; a missing server URL fails the suite (R9) |
| 32 | Package and release | in-progress | cargo publish --workspace --dry-run @ a5e995a: 7 crates packaged and verified | waits for the owner: first release of each crate, then trusted publishing |

## Local environment, 2026-12-25

- Rust 1.99.1 from Nix (no rustup); `rust-toolchain.toml` pins 1.100.1 for CI.
- Servers: PostgreSQL 15.19, 16.15, 17.11, 18.6 and 19rc1; MySQL 8.4.11 and 9.7.2; MongoDB 8.3.13 as a replica set and standalone.
- Gate tools from Nix: cargo-nextest 0.9.149, cargo-hack 0.6.46, cargo-deny 0.20.2 (CI pins its versions in `.config/tools.toml`).

## 0.1.3, 2026-12-27

- The school system reported three faults, M17 to M19, and a fourth, M20, came up while M17 was checked. All are fixed: [faults found in 0.1.2](faults-0.1.2.md). New rule: ADR 0028 (the status names the statement).
- `services::*::a_database_of_0_1_0_keeps_working`, and the same for 0.1.1 and 0.1.2, restore databases made by the released versions on all four databases and run the commands on them.
- `v0.1.3` will mark the commit where the full gate and every CI job have passed.

## 0.1.2, 2026-12-27

- otc-comms tried 0.1.1 and found five new faults, and one that was only partly fixed. All six are fixed: [faults found in 0.1.1](faults-0.1.1.md). New rules: ADR 0026 (`baseline` in production) and ADR 0027 (the reason in the JSON report).
- Full gate @ c4aea68, on a clean `git clone`: nextest 356/356 and nothing skipped, and every other step.
- The service suites also passed on PostgreSQL 15.19, 16.15, 18.6 and 19rc1 and on MySQL 9.7.2.
- `v0.1.2` marks 531f37d, where all 14 CI jobs passed. It is not published on crates.io; that is the owner's step.

## 0.1.1, 2026-12-26

- `v0.1.0` marks e216e95, where all 14 jobs passed.
- The first project to use it reported 11 faults. [Faults found in 0.1.0](faults-0.1.0.md) gives the result, the commit and the test of each, and of one more that was found on the way. They touch rows 14, 15, 17, 18, 22, 29 and 30, which stay `done` on the proof they name.
- CI on 412245c: `ci`, `msrv`, `platforms` and seven of nine `services` jobs passed. PostgreSQL 15 and 16 failed in one new test: the saved 0.1.0 database held `SET transaction_timeout`, which `pg_dump` 17 writes and older servers do not know. The line is gone from the test file; Migrater itself did not change. The suites pass locally on 15.19, 16.15, 17.11, 18.6 and 19rc1.
- `v0.1.1` marks 2f3325c, where all 14 CI jobs that apply passed.

## Changes after the audit, 2026-12-25

- `make:migration --format rust` left its new file behind when `mod.rs` or `registry.rs` lacked a marker comment, and then pointed to `migrater.toml`. Fixed, with `cli::a_missing_marker_leaves_nothing_behind_and_names_its_file` (row 05).
- `cargo db migrate status` now suggests `migrate:status`, still with exit code 2: `cli::a_word_after_migrate_suggests_the_real_command` (row 03).
- The owner's hands-on test on MySQL found that a column's `references` made no foreign key on MySQL 8.4, which ignores the inline form. Fixed: the key is now a clause of its own, and `change_column` refuses a reference it would have dropped. Tests: `services::*::column_references_are_enforced` (row 20), `validate::a_changed_column_cannot_take_a_reference` (row 07).
- The tag `v0.1.0` marks e216e95, where CI is green. `release.yml` runs only on pushes to `main`, so the tag starts no release; the test workflows do run on it.
- CI on e20ddd9: `services` (all nine jobs) and `msrv` passed. `ci` passed every test and failed only in the ledger check, because the checkout held one commit; it now fetches the history. `platforms` failed on Linux; the log needs a login, but `two_competing_processes_apply_once` failed 4 times in 300 runs here, with the exit code 8 that D1 asks for, and now allows it. macOS stopped with a GitHub server error.
- CI on cdeb169, on `main`: all 14 jobs in `ci`, `msrv`, `services` and `platforms` passed, and `release` was skipped as intended. That closed rows 09, 19, 20, 21 and 31.
- CI on e684e32, a documents-only commit: `ci` failed only in the ledger check, because a semicolon touched a commit hash. The check now accepts punctuation: `ledger::a_commit_is_found_next_to_punctuation`. The macOS job was cancelled before its first step.
- The owner finished every step of `TRY_IT.md` on MySQL and then on PostgreSQL on 2026-12-25, and the app answered `/health` on both. After each command the tables, columns, keys and history were checked with the database's own client. The one bug it found is the missing MySQL foreign key above.
- CI on 30d736a: `ci`, `msrv`, all nine `services` jobs, and Linux and Windows passed. The macOS job never started: GitHub reported "The job was not acquired by Runner of type hosted even after multiple attempts" and a shortage of macOS machines. It counts as not run, not as green.
- [How to update Migrater](../UPDATING.md) now holds the steps for every change, for people and AI models. Its gate commands were run exactly as written on 806a565 and passed.
- CI on 8e0cef2: 13 of 14 jobs passed. The macOS job again got no machine from GitHub.
- Error 1419: with the binary log on, an ordinary MySQL account could not run its first migration, because Migrater's own triggers were refused. Reproduced on 8.4.11 and fixed without triggers (ADR 0023). A first step stopped after any statement is finished by the next run, also on tables an older version left. Tests: `migrater-sql/tests/mysql.rs` (6 new), `cli services::an_ordinary_mysql_account_migrates_and_rolls_back`, and all MySQL cases of the contract suite now run as an ordinary account (row 20).
- Found on the way: SQLx was built without TLS, although ADR 0008 asks for rustls. A MySQL password account could not log in unless the server had its password cached, and remote PostgreSQL and MySQL connections failed. Fixed, with `an_ordinary_password_account_logs_in` (row 20) and `remote_connections_have_tls` (row 19).
- Rows 19 and 20 stay `done` on the proof they name. These changes have passed locally on PostgreSQL 17.11 and MySQL 8.4.11 and 9.7.2, and wait for CI.
- Row 32 is the only one left. It waits for the owner.

## Verified so far

- Full R11 gate @ cdeb169, on a clean `git clone`: nextest 242/242 and nothing skipped, and every other step. The script stopped once between nextest and the doctests, on its own disk check, and the remaining steps ran in the same checkout.
- Full R11 gate @ e07f829, on a clean `git clone`, with `CI=true` and every service suite: nextest 234/234 and nothing skipped, fmt, clippy, doctests, cargo hack, cargo deny, xtask. `cargo hack` runs with `--all-targets` (ADR 0014).
- Two earlier attempts did not pass. At 0adb511 a real bug failed one test (SQLite contention, row 15). At e07f829 five MongoDB tests timed out while another build stalled the disk; MongoDB logged single `create` commands of up to 57 seconds. The same tests then passed three times, and the whole gate passed.
- GitHub ran CI on 9e3deac. The audit lists the result.
- MongoDB refused the guide's single-call lease (`$expr` in an upsert, code 224); ADR 0019 amends D15.
- cargo deny flagged `humantime` (via trycmd 1.2.1) as unmaintained; an in-house runner for `tests/cmd` replaced it.
