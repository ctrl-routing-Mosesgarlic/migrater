# Migrater build rules

**Status:** binding. **Applies to:** every change in the `migrater/` repository, by any person or agent.
**Companions:** `docs/MIGRATER_MASTER_PROMPT.md` (how to work) and `docs/MIGRATER_IMPLEMENTATION_GUIDE.md` (what to build).
**Verified against:** the registry, the database manuals and local experiments on 2026-12-18. Re-verify anything marked with a date before you rely on it.

This file is short on purpose. It holds the rules the code cannot show by itself. Each rule has a number, so reviews, ADRs and commit messages can cite it (`R7`, `D4`, `M2`). A rule changes only through an ADR in `docs/adr/` that names the rule and the reason.

---

## Part 1. The eight laws

These come first. A change that breaks one of them is rejected, whatever else it does well.

1. **Complete or absent.** No `TODO`, `FIXME`, `XXX`, `todo!()`, `unimplemented!()`, `unreachable!()` used as a placeholder, `panic!("not implemented")`, empty function bodies, stub handlers, fixed fake data, commented-out code, or comments promising later work. An unfinished feature has **no** CLI command, flag, Cargo feature, public function, enum variant or config key. It does not exist until it works end to end. → R1, R4.
2. **Nothing is used before it exists.** A crate depends only on crates marked `done` in `docs/implementation/ledger.md`, and only along the allowed edges in §R3. Inside a crate, nothing is exported, registered or wired before it is implemented and tested. → R2, R3, R4.
3. **Latest stable releases**, of the Rust toolchain and of every library, verified at the time **in the registry, not from memory**. No pre-releases (`-alpha`, `-beta`, `-rc`, `-pre`). An older pin needs an ADR in `docs/adr/`. → R5.
4. **Contracts first.** Every on-disk or wire format starts in `contracts/`: the migration file format, `migrater.toml`, the JSON report, the runner protocol, exit codes, and Migrater's own bookkeeping tables. A change to Migrater's bookkeeping tables is a new numbered internal migration with a tested `.down.sql`. → R6.
5. **Errors are values.** No `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, `dbg!`, `print!` or `eprint!` outside tests. Typed errors with `#[source]` chains in libraries; exit codes are decided only in the CLI. → R7.
6. **Security defaults.** Credentials only by reference (an environment variable name or a file path), never in `migrater.toml`, history rows, the journal, logs, JSON output, error messages, snapshots or fixtures. Connection strings are redacted before display. TLS for every remote database unless the user opts out explicitly. `unsafe` is forbidden. A trusted runner is started with an argument array, never a shell string. A journal row is written **in the same transaction** as every change the backend can make transactional, and **before and after** every change it cannot. → R8.
7. **Tests ship with the code.** The gate is green after every unit of work. A failure is fixed at its cause: never skipped, `#[ignore]`d, loosened, retried in a loop or hidden with a sleep. → R9.
8. **Single source of truth.** Shared constants, such as exit codes, history column names, state names, format versions and JSON Schemas, are generated from or embedded from `contracts/`, never retyped. → R10.

### What these laws were adapted from

The eight laws were written for a project with a Go control plane, protobuf contracts, node mTLS and signed snapshots. Migrater is a Rust library and CLI with none of those parts, so the laws were translated rather than copied:

| Original wording | Migrater form | Why |
|---|---|---|
| `dataplane-build-rules.md` R3/R4 | This file's R3/R4 | Same idea, this repository |
| Go packages and `controlplane-ledger.md` | Rust crates and `docs/implementation/ledger.md` | There is no Go code |
| Wire changes start in `proto/` | Formats start in `contracts/` | Migrater has no RPC; its contracts are files, tables and JSON |
| Schema changes are numbered migrations with `.down.sql` | Kept for Migrater's **own** bookkeeping tables | The product is itself a migration tool |
| mTLS, Ed25519, argon2id, hashed API keys | Dropped | Migrater has no nodes, snapshots, users or API keys |
| `audit_log` row in the same transaction | Journal row in the same transaction, or before and after | The same guarantee, written for databases where DDL cannot always share a transaction |

If Migrater later gains a server, signed bundles or user accounts, restore the dropped rules through an ADR.

---

## Part 2. Process rules (R)

### R1. Complete or absent
- Applies to code, docs, examples, generated templates and test fixtures.
- A generated empty pair (`up = []`, `down = []`, no irreversible reason) is a draft. Validate its identity and warn. Exclude drafts from execution and history. Refuse a runnable dependency on a draft. An empty seeder is likewise skipped. A nonempty up requires exactly one of a nonempty down or a nonblank irreversible reason.
- `xtask forbid` scans every tracked file for the banned markers in Law 1 and fails CI on a match. The only exemptions are these three exact paths, which quote the markers in prose: `docs/migrater-build-rules.md`, `docs/MIGRATER_IMPLEMENTATION_GUIDE.md`, `docs/MIGRATER_MASTER_PROMPT.md`. Also scan untracked, nonignored files under the workspace before staging.

### R2. The ledger is the build order
- `docs/implementation/ledger.md` has one row per checklist item (01–32) and one row per crate. Status is one of `absent`, `in-progress` or `done`.
- `done` needs **evidence**: the gate command that passed, and the commit hash. No evidence means no `done`.
- Record the implementation commit in a follow-up evidence update after the gate passes. A commit cannot contain its own final hash. Items 01 and 02 share a bootstrap unit for the test harness and checks only. Apply R11 to all existing members. See [ADR 0009](adr/0009-contract-bootstrap.md).

### R3. Crate edges
A crate may depend on another workspace crate only if (a) the edge is listed below **and** (b) the target is `done` in the ledger, or is being built in the same unit.

| Crate | May depend on |
|---|---|
| `migrater-schema` | no workspace crate |
| `migrater-core` | `migrater-schema` |
| `migrater-macros` | no workspace crate (it emits `::migrater::…` paths) |
| `migrater-sql` | `migrater-core`, `migrater-schema` |
| `migrater-nosql` | `migrater-core`, `migrater-schema` |
| `migrater` | `migrater-core`, `migrater-schema`, and optionally `migrater-macros`, `migrater-sql`, `migrater-nosql` |
| `migrater-cli` | `migrater` |
| `migrater-testkit` (unpublished) | `migrater` (dev-dependency only) |
| `xtask` (unpublished) | no workspace crate |
| `examples/*` (unpublished) | `migrater` |

- `migrater-core` never names a concrete driver, `sqlx`, `mongodb` or `clap`.
- `xtask boundaries` reads `cargo metadata` and fails on any edge not in this table.

### R4. Nothing is exposed before it works
- A `pub` item, a `#[cfg(feature)]` gate, a CLI subcommand, a config key or an enum variant appears in the same change as its implementation **and** its tests.
- Public enums that may grow are `#[non_exhaustive]`. A driver that meets a variant it cannot run returns an error naming the variant and the backend. It never panics and never silently skips.
- Match `Operation` exhaustively inside the crate that owns it, so a new variant does not compile until every encoder and renderer decides what to do with it.

### R5. Versions
- Before adding or bumping a dependency, read its versions from the registry (`cargo search`, `cargo info`, or `https://index.crates.io`), not from memory. Record the version and date in the ADR or commit message.
- Prefer the newest stable release. Pre-releases are banned. The one tolerated exception is a pre-release that a dependency pins and Cargo resolves to a stable version; `cargo deny` keeps it visible.
- **MSRV:** `rust-version` in `[workspace.package]` is the highest MSRV among the dependencies, verified on 2026-12-18 as **1.94.1** (from `mongodb` 3.11.0). CI builds on that version and on the latest stable. Raise it only when a dependency requires it, through an ADR.
- Banned crates (`deny.toml` `bans`): `rusqlite` (its `libsqlite3-sys` link conflicts with `sqlx-sqlite`), `openssl-sys` (use rustls), and any crate with an open RustSec advisory.
- `sqlx` feature `mysql-rsa` stays off by default. It only matters for MySQL password exchange over connections without TLS, which Migrater refuses by default (R8).

### R6. Contracts first
- `contracts/` holds the authoritative definitions. Code embeds them with `include_str!` or generates from them in `build.rs` or `xtask contracts`. Changing behaviour means changing the contract first, in the same commit.
- Contract files carry a format number (`format = 1`, `"$id": ".../report.v1.schema.json"`). A breaking change adds a new number. Readers accept every number still listed as supported in `contracts/README.md`.
- Migrater's bookkeeping tables are created by **internal migrations** in `contracts/history/<backend>/NNNN_<name>.up.sql` with a paired `.down.sql`. MongoDB uses numbered pairs of JSON definitions under `contracts/history/mongodb/`. Both directions are tested against a real database. User migrations can never collide with them: internal ones use their own table `_migrater_meta` and their own counter.

### R7. Errors are values
- Library crates use `thiserror` enums. Every variant that wraps another error uses `#[source]` or `#[from]`, so the chain survives.
- Clippy denies `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `dbg_macro`, `print_stdout` and `print_stderr` workspace-wide (`[workspace.lints.clippy]`). `clippy.toml` allows `unwrap` and `expect` **inside `#[test]` functions only**. A test helper outside a `#[test]` function opts in with `#[allow(..., reason = "...")]`.
- `const` assertions (`const { assert!(...) }`) are compile-time checks, not run-time panics, and are allowed.
- The CLI is the only place that maps errors to exit codes and to human or JSON output (`contracts/exit-codes.toml`).
- Never swallow an error. A builder that cannot return `Result` from each call records the first error and returns it from the closing call, as `TableBuilder` does.

### R8. Security
- **Secrets by reference.** `migrater.toml` takes `url_env = "DATABASE_URL"` or `url_file = "..."`, never a URL with a password. A URL with an embedded password is rejected by the config parser with a message saying where to move it.
- **Redaction.** Connection details travel as `Secret<String>` (zeroized on drop, `Debug` and `Display` print `***`). Only `RedactedTarget` (backend, host, port, database name and user, without password, query string or token) may be printed. A test injects a known password and asserts it appears in no output stream, log line, JSON report, journal row or error.
- **TLS.** Remote PostgreSQL, MySQL and MongoDB default to `verify-full` with certificate and host verification. Disabling it needs `tls = "disabled"` in the connection block **and** shows a warning in every run.
- **No `unsafe`.** `unsafe_code = "forbid"` in `[workspace.lints.rust]`.
- **Processes.** The native runner is started with `std::process::Command` and an argument array from config. It is never interpolated into a shell. The launcher refuses any inherited `MIGRATER_RUNNER_DEPTH`, including an empty value. It sets depth and protocol to 1 for the child. A protocol child accepts exactly that pair and cannot launch a nested runner.
- **Files.** Generators create files with `create_new(true)`, reject names that are not `[a-z][a-z0-9_]{0,62}`, and refuse any resolved path outside the configured directory.
- **Journal.** Every change Migrater makes to a target writes a journal row. On a transactional step it is in the same transaction. On a step that cannot be transactional, an `intent` row commits before the change and an `outcome` row after it (D9).
- **Destructive commands** (`migrate:fresh`, `migrate:refresh`, `migrate:rollback`, all mutating `recover` modes, `baseline`) need `--confirm`, a connection with `allow_destructive = true`, and an environment that is not `production`. An **unset environment counts as production**. Unknown environment names fail validation. Enforce this in core for CLI, runner and embedded execution. A dry run never authorizes a later write.

### R9. Tests
- Every unit adds tests that fail without the change. The ledger row lists them.
- Database behaviour is tested against **real servers** (SQLite files, and PostgreSQL, MySQL and MongoDB in CI services). A mock-only test never satisfies a checklist item.
- A required service suite that cannot reach its server **fails**; it never silently skips. `migrater-testkit::services::require("postgres")` returns an error when `MIGRATER_TEST_POSTGRES_URL` is unset in CI (`CI=true`).
- No `sleep` to wait for a condition: wait on the condition with a deadline.
- Concurrency tests use real processes or real connections, and assert on database state through an **independent** connection.
- `cargo nextest` does not run doctests, so the gate always also runs `cargo test --doc`.

### R10. Single source of truth

| Fact | Its one home |
|---|---|
| Exit codes and their meaning | `contracts/exit-codes.toml` → generated `migrater-cli/src/exit.rs` |
| Migration file format | `contracts/migration-file.v1.schema.json` + `migrater-core/src/source/toml.rs` (tested against each other) |
| `migrater.toml` format | `contracts/config.v1.schema.json` |
| JSON report format | `contracts/report.v1.schema.json` (CLI output validated against it in tests) |
| Bookkeeping definitions | `contracts/history/<backend>/` with SQL pairs or MongoDB JSON pairs |
| History states (`applied`, `failed`, …) | `migrater-core::history::State`, rendered from and checked against the SQL `CHECK` lists |
| Checksum encoding | `migrater-schema::Encoder` + `migrater-core::Checksum` (format string `sha256:v1:`) |
| Crate edges | §R3 of this file → `xtask boundaries` |
| Versions of tools and crates | `Cargo.toml` `[workspace.dependencies]`, `rust-toolchain.toml`, `.config/tools.toml` |

If the same fact appears in two places, delete one and generate it from the other.

### R11. Gate
Run from the workspace root after every unit. All must pass.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo nextest run --workspace --all-features --locked
cargo test --workspace --doc --all-features --locked
cargo hack check --workspace --feature-powerset --depth 2 --all-targets --locked
cargo deny check
cargo run --locked -p xtask -- forbid boundaries ledger contracts
```

Require each real service suite in CI and locally when its backend enters the workspace (items 19–21). Missing services must fail the required suite. The bootstrap scope is defined in [ADR 0009](adr/0009-contract-bootstrap.md).

---

## Part 3. Database rules (D)

These come from the database manuals and from experiments on SQLite 3.53.1 and PostgreSQL 16.15 on 2026-12-18. Each rule requires a test in the driver contract suite before its backend can be declared supported.

- **D1. Read-only means read-only.** `status`, `validate`, `--dry-run` and `schema:inspect` create no database file, table, lock, journal row or sidecar file. On SQLite, if the file does not exist, return an empty snapshot without opening it. A read-only SQLite connection can create WAL sidecars. Require a consistent read with a guarantee against creating or modifying target files. Otherwise refuse before SQLite opens the target (exit 3), including live WAL files. Never force immutable mode on a mutable file. Compare directory listings and contents before and after.
- **D2. One connection per run.** Execution, history writes and the lock share one dedicated connection that is never returned to a pool. If cleanup (unlock, rollback) cannot be confirmed, the connection is closed, not reused.
- **D3. Recheck under the lock.** The plan is built from a snapshot. After the lock is held, the snapshot is read again; if it differs, stop with `StalePlan` and write nothing.
- **D4. SQLite takes the write lock up front.** Use `BEGIN IMMEDIATE` with a bounded `busy_timeout`. A deferred transaction that reads first can fail instantly with `SQLITE_BUSY_SNAPSHOT`, which the timeout does not cover. If `COMMIT` returns `SQLITE_BUSY`, retry the `COMMIT`; never rerun the migration.
- **D5. SQLite table rebuilds turn foreign keys off before `BEGIN`.** `PRAGMA foreign_keys` is silently ignored inside a transaction. With enforcement on, dropping the old parent table during a rebuild **deletes** `ON DELETE CASCADE` children, and `foreign_key_check` then reports nothing (reproduced). Sequence: `foreign_keys=OFF` → read it back → `BEGIN IMMEDIATE` → the 12-step rebuild from the SQLite manual → `foreign_key_check` → `COMMIT` → `foreign_keys=ON`. Save and restore the `sqlite_sequence` value. Restore enforcement after rollback too, verify it and discard the connection if restoration fails.
- **D6. SQLite auto-increment ids render as `INTEGER PRIMARY KEY AUTOINCREMENT`.** `BIGINT PRIMARY KEY` stores `NULL` for a missing id, and `BIGINT … AUTOINCREMENT` is a syntax error (both reproduced). SQLite integers are 64-bit, so nothing is lost.
- **D7. SQLite batches are not atomic by themselves.** `sqlx::raw_sql` with several statements keeps the earlier ones when a later one fails. Wrap transactional batches in an explicit transaction. Execute statements forbidden inside transactions individually under D9.
- **D8. PostgreSQL waiters poll; they never block.** Take the lock with `pg_try_advisory_lock(key)` in autocommit, retrying every 250 ms up to `lock_wait`. A waiter blocked in `pg_advisory_lock` deadlocks with `CREATE INDEX CONCURRENTLY` run by the holder (reproduced; polling does not). Release with `pg_advisory_unlock` and close the connection on every exit path. Do not use `sqlx::migrate::Migrator`: its lock does nothing on SQLite and is not released when a run fails.
- **D9. Non-transactional steps are journaled.** PostgreSQL `CREATE INDEX CONCURRENTLY` and friends, every MySQL DDL statement (implicit commit), SQLite `VACUUM`, and MongoDB index builds outside a transaction: commit an `intent` row with the step index, run exactly **one** statement, then commit an `outcome` row. A leftover `intent` without an `outcome` is an ambiguous step: the next run stops with exit code 5 and points to `recover`.
- **D10. PostgreSQL statements outside a transaction go one per call.** Two statements in one simple-query string form an implicit transaction, so `CREATE INDEX CONCURRENTLY` fails there. After every concurrent build, check `pg_index.indisvalid`; `IF NOT EXISTS` reports success over an invalid index.
- **D11. PostgreSQL transactional steps set a lock timeout.** `SET LOCAL lock_timeout` (default 5 s, configurable). SQLSTATE `55P03` aborts the transaction and reports contention, with nothing written.
- **D12. PgBouncer transaction pooling cannot carry Migrater's session lock.** Session-level advisory locks are listed as unsupported in transaction pooling. Document a direct connection (`url_env` pointing at the server or a session-mode pool) and test the lock against a direct connection only.
- **D13. MySQL locks are named, connection-scoped and short.** `GET_LOCK(name, 0)` polled like D8, with `name = "migrater:" + 16 hex digits` (MySQL allows 64 characters). The lock survives `COMMIT`, ends with the connection and exists on one server only; say so in the docs for clusters.
- **D14. MySQL DDL is never treated as transactional.** Each DDL statement commits earlier work implicitly. Atomic DDL covers one statement only. Every MySQL migration that contains DDL runs under D9, one statement at a time, and the report states exactly which statements persisted.
- **D15. MongoDB uses a lease, not a lock.** One document in `_migrater_lock` holds `owner`, `token` (incremented on every takeover, used as a fencing value), `expires_at` computed with the server clock (`$$NOW`), written with `findOneAndUpdate` and majority write concern. Use [the server-time predicate](../contracts/mongodb-takeover.v1.json) for expiry. Atomically match the lease identity and expiry on takeover. Renew and release only with matching owner and token. Renew at a third of the lease time. On lease loss, stop before the next step. DDL cannot carry the token, so every MongoDB step is written to be idempotent and is reconciled against `listIndexes` and `listCollections` before takeover.
- **D16. MongoDB transactions are used only where allowed.** Indexes can be created inside a transaction only on a new or empty collection, and `listCollections` and `listIndexes` are not allowed inside one. Everything else runs under D9.
- **D17. Fresh never leaves the inventory.** `migrate:fresh` drops only objects recorded in `_migrater_objects` for this project, in reverse dependency order, and refuses when the reset scope contains unmanaged objects or objects that unmanaged objects depend on. It never drops a database, schema or server.
- **D18. Rollback is planned whole before it starts.** Any irreversible migration, edited down direction or dependent left behind in the selected batches refuses the whole rollback before the first write.
- **D19. Versions are 14-digit UTC timestamps.** `YYYYMMDDHHMMSS`, stored as 64-bit integers. 12-digit values such as `202612170001` are rejected: they sort before every 14-digit version, so a new migration would run as if it were the oldest.

---

## Part 4. Rust API and macro rules (M)

- **M1. Two traits.** `Change` (up and down) is always written by the author. `Migration` (metadata) is written by hand or generated by `#[derive(Migration)]` or `#[migrater::migration]`. Missing `Change` is a compile error, never a default.
- **M2. The derive goes first.** `#[derive(Migration)]` declares the helper attribute `#[migration(...)]`. When the helper is written **above** the derive and the attribute macro is also in scope, the compiler reports E0659 plus the deny-by-default lint `legacy_derive_helpers` (reproduced on Rust 1.97). Therefore: the prelude exports the derive but **not** the attribute macro, the attribute form is always written by path (`#[migrater::migration(...)]`), and a trybuild test pins the ordering error.
- **M3. One metadata parser.** The derive and the attribute share one parser and one expansion function, so their output cannot drift. A test asserts identical `MigrationMeta` from both forms.
- **M4. Macros name the facade only.** Expansion refers to `::migrater::…` resolved with `proc-macro-crate`, so a renamed dependency (`mig = { package = "migrater" }`) works. The facade declares `extern crate self as migrater;`.
- **M5. Macros reuse the builder.** `schema!` expands to calls on `TableBuilder`, so the macro, the fluent builder and TOML files produce identical `Operation` values. A test compares all three.
- **M6. Diagnostics point at the token.** Every macro error uses `syn::Error::new(span, …)` on the offending token. trybuild `.stderr` files pin the wording.
- **M7. Typestate is real.** `Migrator<Unvalidated> → Validated → Planned`. State structs have private fields, so no other crate can build a later state. `execute(self)` consumes the plan. Compile-fail tests cover premature execution, forged states and reuse.
- **M8. Async boundary.** Generic traits (`Driver`, `Session`, `Tx` with a lifetime-bound `Tx<'s>`) are used inside drivers. `async fn` in `dyn` traits is still unsupported, so the run-time selection layer uses the boxed-future mirror traits (`DynDriver`, `DynSession`, `DynTx`) with blanket implementations. Drivers never implement the mirror by hand.
- **M9. Shared ownership only where needed.** `Arc` for immutable shared configuration and the driver handle. A session or transaction is never shared.
- **M10. Hashes ignore the driver.** Checksums are computed from canonical `Operation` bytes, never from rendered SQL, so a driver or dialect upgrade never marks applied migrations as edited. Decode files as UTF-8, removing exactly one leading UTF-8 BOM before parsing. Canonical SQL encoding converts CRLF to LF only. Preserve other whitespace, embedded BOMs, lone CR and literals.

---

## Part 5. CLI rules (C)

- **C1.** One `clap` parser behind both binaries. Cargo starts `cargo db migrate` as `cargo-db db migrate`; remove exactly one leading `db` (or `mg`). Direct `cargo-db migrate` works too.
- **C2.** Commands that are not finished do not appear in `--help` (R4).
- **C3.** `init --format toml|sql|rust` selects the authoring format. Human output goes to stdout, diagnostics to stderr, and `--output json` writes exactly one document matching `contracts/report.v1.schema.json` to stdout.
- **C4.** Exit codes come from `contracts/exit-codes.toml` only.
- **C5.** Both command names produce byte-identical output except for the program name in usage text (snapshot test).
- **C6.** Before any destructive execution, print the redacted target, the environment and the objects affected, then check the guards in R8.

---

## Part 6. Change control

- **ADRs:** `docs/adr/NNNN-title.md`, one decision each, with context, options, the decision, consequences and source links. Required for an older dependency pin, an MSRV change, a rule change, a new backend or a contract format bump.
- **Public API:** `cargo semver-checks` runs on every pull request after the first release. A breaking change needs a major version bump (or, before 1.0, a minor bump) and a changelog entry.
- **No unrelated refactors** in the same change. **No silent breaking changes** to a crate another crate uses: update every consumer in the same commit.
