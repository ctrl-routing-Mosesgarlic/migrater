# Migrater build rules

**Status:** binding. **Applies to:** every change in the `migrater/` repository, by any person or agent.
**Companions:** `docs/MIGRATER_MASTER_PROMPT.md` (how to work) and `docs/MIGRATER_IMPLEMENTATION_GUIDE.md` (what to build).
**Verified against:** the registry, the database manuals and local experiments on 2026-12-18. Re-verify anything marked with a date before you rely on it.
**Revision 2 (2026-12-18, after review):** one command, `cargo db` (the `mg` name is removed); SQLite read strategy (D1); awaited session close (D2); MongoDB lease filter (D15); retry policy (D20); draft migrations (R1); launcher and runner roles (R8); decoding before hashing (M10); `--output` for output format (C3); bootstrap exemptions for the marker scanner (R1).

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
- **Generated files are drafts, never placeholders.** `make:migration` and `make:seeder` write a file marked `draft = true` (a TOML key, a `-- migrater: draft = true` SQL header, or the `draft = true` macro key). A draft may have empty `up` and `down` sides and **can never be planned or applied**: `migrate` refuses with exit code 3 and names every draft, while `migrate:validate` and `migrate:status` list drafts as warnings. Removing the marker turns the file into a finished migration, which must then have a non-empty `up` side and either a non-empty `down` side or `irreversible = "reason"` (guide §6.2). A draft is the only migration with an empty body that these rules allow.
- **The marker scanner.** `xtask forbid` scans every tracked file for the banned markers of Law 1 and fails CI on a match. The patterns are case-sensitive and live in `.config/forbid.toml`, so the scanner's own source never spells them. The same file lists the exempt paths, by exact path: this file, `docs/MIGRATER_IMPLEMENTATION_GUIDE.md` and `docs/MIGRATER_MASTER_PROMPT.md`, which must name the markers to ban them, and `.config/forbid.toml` itself. The lowercase Clippy lint name `todo` in `Cargo.toml` does not match the uppercase marker. Adding an exemption needs an ADR.
- **Bootstrap order.** The scanner exists before anything it scans: `xtask` is built in checklist item 01, together with the workspace, and every later item runs it.

### R2. The ledger is the build order
- `docs/implementation/ledger.md` has one row per checklist item (01–32) and one row per crate. Status is one of `absent`, `in-progress` or `done`.
- `done` needs **evidence**: the gate command that passed, and the commit hash. No evidence means no `done`.
- Mark a row `done` in the same commit that finishes it. Never mark ahead.

### R3. Crate edges
A crate may depend on another workspace crate only if (a) the edge is listed below **and** (b) the target is `done` in the ledger, or is being built in the same unit.

| Crate | May depend on |
|---|---|
| `migrater-schema` | no workspace crate |
| `migrater-core` | `migrater-schema` |
| `migrater-macros` | no workspace crate (it emits `::migrater::…` paths); `migrater` (dev-dependency only, for trybuild; ADR 0020) |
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
- Migrater's bookkeeping tables are created by **internal migrations** in `contracts/history/<backend>/NNNN_<name>.up.sql` with a paired `.down.sql`. Both directions are tested against a real server. User migrations can never collide with them: internal ones use their own table `_migrater_meta` and their own counter.

### R7. Errors are values
- Library crates use `thiserror` enums. Every variant that wraps another error uses `#[source]` or `#[from]`, so the chain survives.
- Clippy denies `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `dbg_macro`, `print_stdout` and `print_stderr` workspace-wide (`[workspace.lints.clippy]`). `clippy.toml` allows `unwrap` and `expect` **inside `#[test]` functions only**. A test helper outside a `#[test]` function opts in with `#[allow(..., reason = "...")]`.
- `const` assertions (`const { assert!(...) }`) are compile-time checks, not run-time panics, and are allowed.
- The CLI is the only place that maps errors to exit codes and to human or JSON output (`contracts/exit-codes.toml`).
- Never swallow an error. A builder that cannot return `Result` from each call records the first error and returns it from the closing call, as `TableBuilder` does.

### R8. Security
- **Secrets by reference.** `migrater.toml` takes `url_env = "DATABASE_URL"` or `url_file = "..."`, never a URL with a password. A URL with an embedded password is rejected by the config parser with a message saying where to move it.
- **Redaction.** Connection details travel as `Secret<String>` (zeroized on drop, `Debug` and `Display` print `***`). Only `RedactedTarget` (backend, host, port, database name and user, without password, query string or token) may be printed. A test injects a known password and asserts it appears in no output stream, log line, JSON report, journal row or error.
- **TLS.** Remote PostgreSQL and MySQL default to `require` with certificate verification. Disabling it needs `tls = "disabled"` in the connection block **and** shows a warning in every run.
- **No `unsafe`.** `unsafe_code = "forbid"` in `[workspace.lints.rust]`.
- **Processes.** The native runner is started with `std::process::Command` and an argument array from config, never a shell string. The recursion guard has two roles:
  - The **launcher** (the `cargo db` command) refuses to start when `MIGRATER_RUNNER_DEPTH` is set to anything, because that means it is running inside a runner. It starts the runner with `MIGRATER_RUNNER_DEPTH=1`.
  - The **runner** accepts the variable unset, when a person starts it directly and it acts as its own launcher, or set to exactly `1`. It refuses any other value.
  - A runner never starts another process that runs migrations, so a nested launch always meets a launcher that refuses.
- **Files.** Generators create files with `create_new(true)`, reject names that are not `[a-z][a-z0-9_]{0,62}`, and refuse any resolved path outside the configured directory.
- **Journal.** Every change Migrater makes to a target writes a journal row. On a transactional step it is in the same transaction. On a step that cannot be transactional, an `intent` row commits before the change and an `outcome` row after it (D9).
- **Destructive commands** (`migrate:fresh`, `migrate:refresh`, `migrate:rollback`, `recover --mark-*`, `baseline`) need `--confirm`, a connection with `allow_destructive = true`, and an environment that is not `production`. An **unset environment counts as production**. `recover --mark-*` may instead name the one interrupted migration with `--migration`, plus `--confirm` (ADR 0025), and `baseline` may name its database with `--database`, plus `--confirm` (ADR 0026).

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
| Exit codes and their meaning | `contracts/exit-codes.toml` → generated `migrater-cli/src/exit.rs`; each `FailureKind` maps to exactly one code |
| Failure classification and retry safety | `migrater-core::FailureKind` (D20) |
| Resolved configuration | `migrater-core::config::ResolvedConfig`, built by the one pipeline in guide §12.1 |
| Banned markers and exempt paths | `.config/forbid.toml` |
| Migration file format | `contracts/migration-file.v1.schema.json` + `migrater-core/src/source/toml.rs` (tested against each other) |
| `migrater.toml` format | `contracts/config.v1.schema.json` |
| JSON report format | `contracts/report.v1.schema.json` (CLI output validated against it in tests) |
| Bookkeeping table definitions | `contracts/history/<backend>/*.sql` (embedded with `include_str!`) |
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
cargo hack check --workspace --feature-powerset --depth 2 --no-dev-deps --locked
cargo deny check
cargo run -p xtask -- forbid boundaries ledger contracts
```

Service suites (PostgreSQL, MySQL, MongoDB) run in CI on every push and locally through `cargo run -p xtask -- services up`.

---

## Part 3. Database rules (D)

These come from the database manuals and from experiments on SQLite 3.53.1 and PostgreSQL 16.15 on 2026-12-18. Each rule has a test in `migrater-testkit::contract`.

- **D1. Read-only means read-only.** `migrate:status`, `migrate:validate`, every `--dry-run`, `schema:inspect` and `debug-migrations` create no database, file, table, lock or journal row, and change no data. A read that cannot meet this is **refused** with exit code 8, never attempted. Two facts from SQLite make this subtle. A read-only open of a WAL database creates `-wal` and `-shm` files (reproduced on SQLite 3.53.1, and independently on 3.54.0). The `immutable` option creates nothing, but it **misses committed changes still in the `-wal` file** (reproduced: it saw 1 row where there were 2). So the SQLite driver inspects the file header and the sidecar files *before* opening, and chooses:

  | State on disk | Read used | Why |
  |---|---|---|
  | No file, or a 0-byte file | None; history is empty | Nothing to read |
  | Rollback-journal mode, no `-journal` file | Read-only open | Creates nothing |
  | Rollback-journal mode, `-journal` present | Refuse | A writer is active or was interrupted; reading may require a rollback, which is a write |
  | WAL mode, `-wal` and `-shm` both present | Read-only open through them | Creates nothing, and sees changes not yet copied into the main file |
  | WAL mode, neither present | `immutable` open, then confirm the main file's size and modification time are unchanged and no `-wal` appeared; retry once, then refuse | No connection is open, so the main file holds every change |
  | WAL mode, only one of the two present | Refuse | Inconsistent state that only a writing connection repairs |

  Through existing sidecars, SQLite may update the shared-memory index as part of an ordinary read. That creates no file and changes no data. Tests compare directory listings and file contents before and after, in every row of the table.
- **D2. One connection per run, closed and awaited.** Execution, history writes, the journal and the lock share one dedicated connection that is never returned to a pool. Inspectors, history and journal stores used during a run are views of that same session, never separate connections. The session is closed, and the close awaited, on every path before the result is reported. A dropped connection is only closed later, in the background; in the reference slice that left WAL sidecar files behind after a run had reported success. If cleanup (unlock, rollback) cannot be confirmed, the connection is closed, not reused.
- **D3. Recheck under the lock.** The plan is built from a snapshot. After the lock is held, the snapshot is read again; if it differs, stop with `StalePlan` (`FailureKind::Contention`, exit 4) and write nothing.
- **D4. SQLite takes the write lock up front.** Use `BEGIN IMMEDIATE` with a bounded `busy_timeout`. A deferred transaction that reads first can fail instantly with `SQLITE_BUSY_SNAPSHOT`, which the timeout does not cover. If `COMMIT` returns `SQLITE_BUSY`, retry the `COMMIT`; never rerun the migration.
- **D5. SQLite table rebuilds turn foreign keys off before `BEGIN`.** `PRAGMA foreign_keys` is silently ignored inside a transaction. With enforcement on, dropping the old parent table during a rebuild **deletes** `ON DELETE CASCADE` children, and `foreign_key_check` then reports nothing (reproduced). Sequence: `foreign_keys=OFF` → read it back → `BEGIN IMMEDIATE` → the 12-step rebuild from the SQLite manual → `foreign_key_check` → `COMMIT` → `foreign_keys=ON`. Save and restore the `sqlite_sequence` value.
- **D6. SQLite auto-increment ids render as `INTEGER PRIMARY KEY AUTOINCREMENT`.** `BIGINT PRIMARY KEY` stores `NULL` for a missing id, and `BIGINT … AUTOINCREMENT` is a syntax error (both reproduced). SQLite integers are 64-bit, so nothing is lost.
- **D7. SQLite batches are not atomic by themselves.** `sqlx::raw_sql` with several statements keeps the earlier ones when a later one fails. Always run inside an explicit transaction.
- **D8. PostgreSQL waiters poll; they never block.** Take the lock with `pg_try_advisory_lock(key)` in autocommit, retrying every 250 ms up to `lock_wait`. A waiter blocked in `pg_advisory_lock` deadlocks with `CREATE INDEX CONCURRENTLY` run by the holder (reproduced; polling does not). Release with `pg_advisory_unlock` and close the connection on every exit path. Do not use `sqlx::migrate::Migrator`: its lock does nothing on SQLite and is not released when a run fails.
- **D9. Non-transactional steps are journaled.** PostgreSQL `CREATE INDEX CONCURRENTLY` and friends, every MySQL DDL statement (implicit commit), SQLite `VACUUM`, and MongoDB index builds outside a transaction: commit an `intent` row with the step index, run exactly **one** statement, then commit an `outcome` row. A leftover `intent` without an `outcome` is an ambiguous step: the next run stops with exit code 5 and points to `recover`.
- **D10. PostgreSQL statements outside a transaction go one per call.** Two statements in one simple-query string form an implicit transaction, so `CREATE INDEX CONCURRENTLY` fails there. After every concurrent build, check `pg_index.indisvalid`; `IF NOT EXISTS` reports success over an invalid index.
- **D11. PostgreSQL transactional steps set a lock timeout.** `SET LOCAL lock_timeout` (default 5 s, configurable). SQLSTATE `55P03` aborts the transaction and reports contention, with nothing written.
- **D12. PgBouncer transaction pooling cannot carry Migrater's session lock.** Session-level advisory locks are listed as unsupported in transaction pooling. Document a direct connection (`url_env` pointing at the server or a session-mode pool) and test the lock against a direct connection only.
- **D13. MySQL locks are named, connection-scoped and short.** `GET_LOCK(name, 0)` polled like D8, with `name = "migrater:" + 16 hex digits` (MySQL allows 64 characters). The lock survives `COMMIT`, ends with the connection and exists on one server only; say so in the docs for clusters.
- **D14. MySQL DDL is never treated as transactional.** Each DDL statement commits earlier work implicitly. Atomic DDL covers one statement only. Every MySQL migration that contains DDL runs under D9, one statement at a time, and the report states exactly which statements persisted.
- **D15. MongoDB uses a lease, not a lock.** One document per project in `_migrater_lock` holds `owner`, `token` (a fencing value incremented on every change of owner) and `expires_at`, always computed from the server clock. Renewal and takeover are one `findOneAndUpdate` without upsert; creating a missing lease is a second `findOneAndUpdate` with upsert and the filter `{ _id: <project>, owner: { $exists: false } }`, because MongoDB refuses `$expr` in an upsert's query (reproduced on 8.3.13, ADR 0019):
  - **Filter:** `{ _id: <project>, $or: [ { owner: <me> }, { $expr: { $lt: ["$expires_at", "$$NOW"] } } ] }`. `$$NOW` is an aggregation variable, so it is only valid inside `$expr`; `{ expires_at: { $lt: "$$NOW" } }` would compare against the literal string.
  - **Update:** an aggregation pipeline that sets `owner`, increments `token` when the owner changes, and sets `expires_at` to `$$NOW` plus the lease time.
  - **Options:** return the document after the update, write concern `majority`; `upsert: true` only on the creating call. A duplicate-key error from that upsert means another runner holds an unexpired lease: poll until `lock_wait` runs out, then exit 4.
  - **Fencing:** every journal and history write carries the token and only succeeds while the lease document still holds it. On a replica set that check and the write share a transaction. On a standalone server it is a check followed by a write, and the gap is journaled.
  - **Renewal and loss:** renew at a third of the lease time. If renewal fails, stop before the next step. DDL cannot carry the token, so every MongoDB step is idempotent and is reconciled against `listIndexes` and `listCollections` before work continues after a takeover.
  - **Status:** proved by `crates/migrater-testkit/tests/services.rs` against MongoDB 8.3.13, replica set and standalone (ADR 0019).
- **D16. MongoDB transactions are used only where allowed.** Indexes can be created inside a transaction only on a new or empty collection, and `listCollections` and `listIndexes` are not allowed inside one. Everything else runs under D9.
- **D17. Fresh never leaves the inventory.** `migrate:fresh` drops only objects recorded in `_migrater_objects` for this project, in reverse dependency order, and refuses when the reset scope contains unmanaged objects or objects that unmanaged objects depend on. It never drops a database, schema or server. It also refuses when an object that raw SQL would create again is still there, and it never leaves history and tables disagreeing, wherever it stops (ADR 0024).
- **D18. Rollback is planned whole before it starts.** Any irreversible migration, edited down direction or dependent left behind in the selected batches refuses the whole rollback before the first write.
- **D19. Versions are 14-digit UTC timestamps.** `YYYYMMDDHHMMSS`, stored as 64-bit integers. 12-digit values such as `202612170001` are rejected: they sort before every 14-digit version, so a new migration would run as if it were the oldest.
- **D20. Retry only what is safe to retry.** The decision comes from `FailureKind`, never from matching error text:

  | Situation | Policy |
  |---|---|
  | Waiting for the lock or lease | Poll up to `lock_wait`, then exit 4 |
  | SQLite `SQLITE_BUSY` on `COMMIT` | Retry the `COMMIT` only |
  | Read-only inspection disturbed by a writer | Retry once, then exit 8 |
  | Failed transactional step | Explicit, awaited rollback; classify; never retried automatically |
  | Ambiguous non-transactional outcome | Stop; inspect and resolve with `recover`; exit 5 |
  | Completed migration | Never replayed automatically |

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
- **M10. Identity ignores drivers and incidental encoding.** Two stages, always in this order:
  1. **Decoding**, for every source file before it is parsed: remove one leading UTF-8 byte-order mark; refuse UTF-16 and invalid UTF-8 with `Error::Encoding`; never guess an encoding.
  2. **Canonical encoding** of the parsed operations: line endings in raw SQL become LF. Nothing else is normalised, so a changed string literal changes the checksum.

  Checksums are computed from canonical `Operation` bytes, never from rendered SQL, so a driver or dialect upgrade never marks applied migrations as edited. Tested: a TOML file saved with a byte-order mark and CRLF line endings has the same checksum as the equivalent Rust migration.

---

## Part 5. CLI rules (C)

- **C1.** One command, `cargo db`, from one binary, `cargo-db`. There is no second name. Cargo starts `cargo db migrate` as `cargo-db db migrate`; the parser removes exactly one leading `db`. A direct `cargo-db migrate` works too; `cargo-db db db migrate` is rejected.
- **C2.** Commands that are not finished do not appear in `--help` (R4).
- **C3.** Human output goes to stdout, diagnostics to stderr, and `--output json` writes exactly one document matching `contracts/report.v1.schema.json` to stdout. `--output` (human or json) is global and only ever means the shape of what the command prints. `--format` belongs only to `init` and `make:*`, where it means the format of the files written. `cargo db init --format rust --output json` is valid and unambiguous.
- **C4.** Exit codes come from `contracts/exit-codes.toml` only.
- **C5.** The CLI holds no database logic. Every command goes through the facade (`Database`, `Migrator` and the inspector), so an embedded application and the CLI run the same path: parse → resolve the project → `ResolvedConfig` → plan → safety policy → execute → report.
- **C6.** Before any destructive execution, print the redacted target, the environment and the objects affected, then check the guards in R8.

---

## Part 6. Change control

- **ADRs:** `docs/adr/NNNN-title.md`, one decision each, with context, options, the decision, consequences and source links. Required for an older dependency pin, an MSRV change, a rule change, a new backend or a contract format bump.
- **Public API:** `cargo semver-checks` runs on every pull request after the first release. A breaking change needs a major version bump (or, before 1.0, a minor bump) and a changelog entry.
- **No unrelated refactors** in the same change. **No silent breaking changes** to a crate another crate uses: update every consumer in the same commit.