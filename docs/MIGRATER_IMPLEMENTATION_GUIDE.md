# Migrater implementation guide

**What this is:** the blueprint for building Migrater, a Rust schema-migration library with one Cargo command, `cargo db`. It covers the architecture, the full repository layout, the domain model, the per-database playbooks, the CLI, testing and release, and the ordered build checklist.
**Read with:** `docs/migrater-build-rules.md` (binding rules, cited here as R*, D*, M*, C*) and `docs/MIGRATER_MASTER_PROMPT.md` (how an agent works through this guide).
**Research date:** 2026-12-18. Every version and database behaviour below was checked in the registry, the manuals or a local experiment on that date. Re-check anything time-sensitive before using it (R5).

### Revision 2 (2026-12-18): changes after the independent review

| Review finding | Resolution | Where |
|---|---|---|
| One command name wanted | `cargo mg` removed; the only command is `cargo db`, from the binary `cargo-db` | §4, §5, §11, §15, rule C1 |
| 5.1 SQLite read-only open creates WAL sidecars | Confirmed. `immutable` alone is also wrong: it misses committed changes in the `-wal` file. The driver now picks the read from the file header and sidecars, or refuses with exit 8. Implemented and tested in the slice | §9.1, rule D1 |
| 5.2 SQLite rebuild cascade | Confirmed independently; stays a permanent regression test | §13.2, rule D5 |
| 5.3 Runner recursion guard contradicts itself | Separate launcher and runner roles | §10.4, rule R8 |
| 5.4 `--format` means two things | Output shape is `--output human\|json`; `--format` only for files written by `init` and `make:*` | §11, rule C3 |
| 5.5 Byte-order mark versus "CRLF only" | Decoding (strip one BOM, refuse other encodings) happens before parsing; canonical encoding normalises CRLF only. Implemented and tested | §6.1, rule M10 |
| 5.6 Empty generated migrations versus reversibility | Three explicit states: draft, reversible, irreversible. Drafts never run. Implemented and tested | §6.2, §12, rule R1 |
| 5.7 MongoDB lease filter | `$$NOW` used inside `$expr`; upsert and fencing spelled out; marked as needing real-server proof | §9.4, rule D15 |
| 5.8 Bootstrap order and scanner exemptions | Workspace and `xtask` are now item 01, fixtures item 02; exemptions listed in `.config/forbid.toml`, including the master prompt | §15, rule R1 |
| 5.9 Reference slice not found | The archive is delivered beside these documents and is unpacked at item 01 (§16) | §16 |
| 6 Additional engineering concepts | Adopted as core types that all compose around one session | §4.5 |
| 7 What stays outside Migrater | Adopted as explicit non-goals | §1 |
| Session dropped instead of closed (found while fixing 5.1) | `Session::close` is awaited on every path before reporting | §4.5, rule D2 |

---

## Contents

1. Product summary
2. What changed from the earlier research
3. Verified toolchain and dependency versions
4. Architecture
5. Repository layout
6. Domain model
7. Bookkeeping tables and the journal
8. Execution lifecycle
9. Backend playbooks
10. Macros and the native Rust API
11. Command-line interface
12. Configuration and file formats
13. Testing strategy
14. Continuous integration and release
15. Ordered build checklist (01–32)
16. Reference slice: verified code
17. Decisions to record as ADRs on day one
18. Sources

---

## 1. Product summary

Migrater lets a developer describe schema changes once and apply them safely to SQLite, PostgreSQL, MySQL or MongoDB. A migration can be written three ways, and all three go through the **same planner, history rules and drivers**:

| Authoring mode | Who it is for | How it runs |
|---|---|---|
| **Declarative files** (TOML, or paired `.up.sql`/`.down.sql`) | Any project in any language | The installed CLI reads them directly. No Rust project needed. |
| **Native Rust** (`impl Change` + derive or attribute) | Rust applications needing logic, compile-time checks or custom code | A small project-local runner binary, or embedded in the app at start-up |
| **Embedded API** | Rust services that migrate on boot with their own pool | `Migrator::new(…).validate()?.plan()?.execute().await?` |

### Where Migrater fits

Several Rust tools already exist, so Migrater must earn its place. Verified on 2026-12-18:

- **SQLx 0.9.1** has checksums and SQL files, but no batches, no dependency graph and no dry run. Its lock does nothing on SQLite and stays held after a failed PostgreSQL run (read in the source and reproduced in a test). It leaves no trace when a non-transactional migration fails halfway.
- **SeaORM Migration** has `up`, `down`, `status`, `fresh`, `refresh` and `reset`.
- **refinery** is forward-only by design.
- **Laravel now documents a first-party Rust edition** whose migrations are forward-only, with no distributed lock. "Laravel-style commands in Rust" is therefore not a differentiator by itself.

Migrater's defensible ground, strongest first:

1. A step-level journal and an audited `recover` command for work that cannot be transactional.
2. Safe batch rollback (`--steps N`) that refuses irreversible or edited migrations before the first write.
3. A lock on every backend, SQLite and MongoDB included.
4. A dependency graph with deterministic ordering.
5. One history model across SQL and MongoDB.
6. Dry runs that never touch the target.
7. Declarative migrations usable from non-Rust projects.

### What stays outside Migrater

Migrater is a migration toolkit, not an application framework. Keeping the boundary tight lets other Rust libraries share its abstractions while each stays independently installable.

| Inside Migrater | Outside (separate libraries, if ever) |
|---|---|
| Schema migrations, builders and inspection | General-purpose ORM |
| Database connection adapters for migrating | Application validation (database constraints stay authoritative, since application checks race with concurrent writes) |
| Migration history, journal and recovery | HTTP middleware, controllers and routing |
| Seeders | Authentication |
| Migration-specific configuration (`migrater.toml`) | General-purpose configuration framework |
| Transaction and lock management for migrations | Service containers, dependency-injection frameworks, general CLI frameworks |

---

## 2. What changed from the earlier research

The uploaded research and plan were mostly sound. These points were wrong or missing, and the guide fixes them.

| # | Earlier assumption | What is true (and how it was checked) | Consequence |
|---|---|---|---|
| 1 | Example versions such as `202612170001` (12 digits) | 12-digit values sort **before** every 14-digit timestamp such as `20251201005633`, so the newer migration would run first | `Version` accepts only real 14-digit UTC timestamps; the derive rejects 12 digits at compile time (D19) |
| 2 | `#[derive(Migration)]` with helper `#[migration]` plus an attribute macro also named `migration` "just works" | Works when the derive is listed first. Helper above derive with the macro in scope: **E0659** + deny-by-default `legacy_derive_helpers` (tested on Rust 1.97) | Prelude omits the attribute macro; attribute written as `#[migrater::migration]`; trybuild pins the error (M2) |
| 3 | `table.id()` as "BigInt primary auto-increment" on every backend | On SQLite only `INTEGER PRIMARY KEY` auto-assigns; `BIGINT PRIMARY KEY` stores NULL; `BIGINT … AUTOINCREMENT` is a syntax error (tested) | SQLite renderer maps auto-increment ids to `INTEGER PRIMARY KEY AUTOINCREMENT` (D6) |
| 4 | Reuse SQLx's migration infrastructure | SQLx's lock does nothing on SQLite, is not released when a run fails, and its waiters block | Migrater owns its locking and history; it uses SQLx only for connections and queries (D8) |
| 5 | PostgreSQL advisory lock on a pinned session | A second runner **blocked** in `pg_advisory_lock` deadlocks with `CREATE INDEX CONCURRENTLY` (reproduced); polling `pg_try_advisory_lock` avoids it (reproduced) | Waiters poll in autocommit (D8) |
| 6 | SQLite rebuild = copy, drop, rename | `PRAGMA foreign_keys=OFF` is silently ignored inside a transaction; the drop then cascades and **deletes child rows**, and `foreign_key_check` reports nothing (reproduced) | Foreign keys switched off before `BEGIN`, read back, checked after (D5) |
| 7 | `raw_sql` batches are atomic | Not on SQLite: earlier statements persist when a later one fails | Every SQLite script runs inside an explicit transaction (D7) |
| 8 | SeaQuery renders all DDL | SeaQuery 1.0.2 **panics** on several SQLite `ALTER` forms (multi-option, modify column, add or drop foreign key, drop constraint) | DDL is rendered by Migrater's own exhaustive renderer; SeaQuery is not used for DDL (ADR-0003) |
| 9 | MySQL migrations can be transactional | Every DDL statement commits implicitly; atomic DDL covers one statement | MySQL DDL always runs journaled, one statement at a time (D14) |
| 10 | MongoDB transactions cover DDL | Indexes can be created in a transaction only on a new or empty collection; listing collections or indexes is not allowed inside one | Mongo steps journaled and idempotent; lease with fencing token (D15, D16) |
| 11 | A transaction pooler is fine | PgBouncer transaction pooling does not support session-level advisory locks | Document a direct or session-mode connection for migrations (D12) |
| 12 | `rusqlite` usable beside SQLx | `sqlx-sqlite` 0.9.1 accepts `libsqlite3-sys < 0.41`; `rusqlite` 0.44 needs 0.41, so the graph does not resolve | `rusqlite` banned in `deny.toml` (R5) |
| 13 | `cargo nextest` covers all tests | nextest does not run doctests | Gate runs `cargo test --doc` too (R9) |
| 14 | Checksums of rendered SQL | A driver upgrade would mark every applied migration as edited | Hash canonical operations; normalise CRLF only (M10) |

---

## 3. Verified toolchain and dependency versions

Read from `index.crates.io` on 2026-12-18; Rust release from the Rust blog. Re-check before pinning (R5).

| Item | Version | Its MSRV | Use |
|---|---|---|---|
| Rust stable | **1.100.1** (2026-11-27) | — | `rust-toolchain.toml` for development |
| Workspace MSRV | **1.94.1** | — | `rust-version` (set by `mongodb`) |
| Edition / resolver | 2024 / `resolver = "3"` | — | Virtual workspace must set the resolver explicitly |
| `sqlx` | 0.9.1 | 1.94.0 | SQL connections; `default-features = false`, `runtime-tokio`, `tls-rustls-ring-webpki`, per-backend features |
| `mongodb` | 3.11.0 | 1.94.1 | MongoDB driver (tokio, rustls); `bson` 3.1.0 |
| `tokio` | 1.54.2 | 1.85 | The only async runtime (ADR-0004) |
| `clap` | 4.6.10 | 1.85 | CLI parsing (`derive`) |
| `serde` / `serde_json` | 1.0.230 / 1.0.157 | 1.71 | Serialisation |
| `toml` / `toml_edit` | 1.2.3 / 0.25.22 | 1.76 | Reading files; editing the registry file without losing comments |
| `sha2` | 0.11.3 | 1.88 | Checksums |
| `thiserror` | 2.0.21 | 1.77 | Error enums |
| `syn` / `quote` / `proc-macro2` | 3.0.10 / 1.0.47 / 1.0.107 | 1.71 | Macros |
| `proc-macro-crate` | 3.5.0 | 1.82 | Renamed-dependency support (M4) |
| `secrecy` / `zeroize` | 0.10.3 / 1.9.2 | 1.60 / 1.85 | Secrets (R8) |
| `jiff` | 1.1.1 | 1.85 | UTC timestamps, durations |
| `tracing` / `tracing-subscriber` | 0.1.45 / 0.3.24 | 1.71 | Diagnostics |
| `camino` | 1.2.6 | 1.61 | UTF-8 paths in config and output |
| `trybuild` | 1.0.128 | 1.88 | Compile-fail tests |
| `insta` / `trycmd` | 1.49.0 / 1.2.1 | 1.66 / 1.85 | Snapshot and CLI tests |
| `assert_cmd` / `predicates` | 2.2.2 / 3.1.4 | 1.85 / 1.74 | Process tests |
| `proptest` | 1.12.0 | 1.88 | Planner and checksum properties |
| `tempfile` | 3.27.0 | 1.63 | Disposable directories |
| `testcontainers` + `-modules` | 0.29.2 / 0.16.0 | 1.89 | Optional local service start-up (CI uses service containers) |
| `cargo-nextest` | 0.9.154 | 1.91 | Test runner |
| `cargo-deny` | 0.22.3 | 1.95 | Licences, bans, advisories |
| `cargo-hack` | 0.6.48 | 1.85 | Feature powerset checks |
| `cargo-semver-checks` | 0.52.0 | 1.93 | API compatibility |
| `cargo-llvm-cov` | 0.9.4 | 1.87 | Coverage |
| `release-plz` | 0.5.0 | — | Release PRs and changelog |

**Not used, on purpose:** `sea-query` for DDL (panics on unsupported SQLite forms; see §2 item 8), `rusqlite` (link conflict), `sqlx::migrate` (lock behaviour), `async-trait` (the boxed-future mirror traits do the same with no dependency), `anyhow` in libraries (typed errors only; the CLI may use it at `main` only if an ADR says so).

---

## 4. Architecture

### 4.1 Crates and their single responsibility

| Crate | Published | Owns | Never contains |
|---|---|---|---|
| `migrater-schema` | yes | Validated identifiers, column and document types, `Operation` enum, builders, canonical encoding | I/O, async, database crates |
| `migrater-core` | yes | Identity types, `Change`/`Migration`, registry, sources (TOML/SQL loaders), configuration pipeline (`ResolvedConfig`), planner, typestate engine, driver and store traits, run context, failure classification, lock policy, guards, reports, secrets | Concrete drivers, `sqlx`, `mongodb`, `clap`, process exit |
| `migrater-macros` | yes (`proc-macro`) | `#[derive(Migration)]`, `#[migration]` attribute, `schema!` | Any runtime type; it emits facade paths |
| `migrater-sql` | yes | SQLite, PostgreSQL, MySQL drivers, renderers, introspection, locks, rebuilds | Planning logic |
| `migrater-nosql` | yes | MongoDB driver, lease, document renderer, introspection | SQL |
| `migrater` | yes | Facade (`Database`, `Migrator`, inspector), prelude, feature forwarding, `register_migrations!`, run-time backend selection, embedded API | Logic of its own beyond wiring |
| `migrater-cli` | yes | Argument parsing, mapping arguments onto the configuration pipeline, generators, runner launcher, output, exit codes, the `cargo-db` binary | Database logic (rule C5) |
| `migrater-testkit` | no | Driver contract suite, fixtures, service handles, crash injection, filesystem diffing | Production code paths |
| `xtask` | no | Boundary, ledger, forbidden-marker and contract checks; release preflight | Anything shipped |

### 4.2 Dependency graph

Arrows read "depends on". The graph is acyclic and enforced by `xtask boundaries` (R3).

```
cargo db ────────────► migrater-cli ──► migrater ──┬──► migrater-sql ────┐
                                          ▲         ├──► migrater-nosql ──┤
your Rust app ────────────────────────────┘         ├──► migrater-macros  │
                                                    └──────────────┬──────┘
                                                                   ▼
                                                            migrater-core
                                                                   ▼
                                                           migrater-schema
```

### 4.3 Data flow of one run

```
discover ─► load ─► compile ─► validate ─► order ─► read snapshot ─► plan
                                                                       │
             report ◄─ release lock ◄─ commit ◄─ execute + journal ◄─ lock + recheck
```

- **Discover** finds files (TOML, SQL pairs) and the native registry.
- **Compile** evaluates every migration's `up` and `down` once into plain `Operation` lists, so planning never calls user code twice.
- **Validate** checks identity, duplicates, references, cycles and backend capabilities, with no database.
- **Plan** compares the ordered registry with a read-only snapshot. `--dry-run` stops here and prints the plan.
- **Lock + recheck** takes the backend lock on a dedicated connection and reads the snapshot again (D3).
- **Execute** runs each step per its transaction mode, journaling as it goes (§8).

### 4.4 The two dispatch layers

Drivers implement **generic** traits with associated types, so a borrowed transaction cannot outlive its session (M8). The engine stores a `Box<dyn DynDriver>` so a backend can be chosen at run time from a URL. Blanket implementations bridge the two; no driver writes boxed futures by hand. The verified code is in §16.2.

### 4.5 Core execution types, all around one session

These types give each responsibility one home. The rule that binds them: **during a run, every store and inspector is a view of the one dedicated session (D2)**. None of them may open a connection of its own. Outside a run, a read-only inspector opens its own read-only connection under rule D1.

| Type | Crate | Responsibility |
|---|---|---|
| `ResolvedConfig` | core (`config/`) | Immutable result of the one pipeline: arguments → `MIGRATER_*` variables → `migrater.toml` → defaults → validation. Shared as `Arc<ResolvedConfig>` |
| `ExecutionPolicy` | core (`config/policy.rs`) | Destructive-command safeguards, allowed environments, `lock_wait`, out-of-order permission; derived from `ResolvedConfig` |
| `RunMetadata` | core (`context.rs`) | `RunId`, tool version, started-at, host, redacted target |
| `RunContext` | core (`context.rs`) | Immutable bundle of `Arc<ResolvedConfig>`, `ExecutionPolicy`, `RunMetadata` and the observer, passed by reference to every stage |
| `CapabilitySet` | core (`driver/capability.rs`) | What a backend can do in a transaction, per operation; answered before the first write |
| `HistoryStore`, `JournalStore` | core traits, implemented by each driver's `Tx` and `Session` | Read and write `_migrater_history` and `_migrater_journal` **through the run's session** |
| `SchemaInspector` | core trait, implemented by drivers | Tables, columns, indexes, constraints, collections; borrowed from the session during a run, or opened read-only outside one |
| `FailureKind` | core (`error.rs`) | Classifies every error for exit codes and retry safety (D20). Implemented in the slice |
| `ExecutionReport` | core (`report.rs`) | Structured evidence per step: durations, lock wait, batch, journal ids; serialised as report v1 |
| `RedactedTarget` | core (`secret.rs`) | The only displayable form of a connection |
| `MigrationObserver` | core trait; CLI, tracing and testkit implement it | Receives events (planned, lock waited, step started or finished, committed). Methods take `&self` and return nothing, so an observer can watch a run but never change it |

```rust
pub trait Session: Send {
    type Tx<'s>: Tx + HistoryStore + JournalStore where Self: 's;
    type Inspector<'s>: SchemaInspector where Self: 's;
    fn begin_locked(&mut self) -> impl Future<Output = Outcome<Self::Tx<'_>>> + Send;
    fn inspector(&mut self) -> Self::Inspector<'_>;
    fn close(self) -> impl Future<Output = Outcome<()>> + Send;
}
```

The borrow checker enforces the composition: an inspector or transaction borrowed from the session cannot outlive it. A second, separately acquired connection has no way into a run.

The developer-facing entry point in the facade composes the same pieces:

```rust
use migrater::prelude::*;

let config = ResolvedConfig::discover()?.resolve(Overrides::default())?; // the CLI passes its arguments here
let database = Database::connect(config).await?;
let exists = database.inspector().await?.table_exists("users").await?; // read-only (D1)
let report = database.migrator(registry).await?.validate()?.plan()?.execute().await?;
```

`migrator` is awaited because it reads the history snapshot (a D1 read) that the plan is built from; the snapshot is checked again under the lock (D3).

---

## 5. Repository layout

Every file has one job. Folders group by responsibility, not by layer. Files marked † are generated from `contracts/` and never edited by hand (R10).

```
migrater/
├── AGENTS.md                         Entry point for agents: links the master prompt, rules, guide and ledger
├── README.md                         What it is, install, 60-second quick start
├── CHANGELOG.md                      Maintained by release-plz
├── CONTRIBUTING.md                   Gate commands, ledger workflow, ADR process
├── SECURITY.md                       How to report a vulnerability
├── LICENSE-MIT
├── LICENSE-APACHE
├── Cargo.toml                        Virtual workspace: members, [workspace.package], [workspace.dependencies], [workspace.lints]
├── Cargo.lock                        Committed; CI uses --locked
├── rust-toolchain.toml               Development toolchain (latest stable, components rustfmt + clippy)
├── rustfmt.toml                      Formatting policy
├── clippy.toml                       Test-only allowances (R7)
├── deny.toml                         Licences, bans (rusqlite, openssl-sys), advisories, sources
├── .gitattributes                    *.sql *.toml *.rs text eol=lf (keeps checksums stable)
├── .gitignore
├── .cargo/
│   └── config.toml                   alias: xtask = "run -p xtask --"
├── .config/
│   ├── forbid.toml                   Banned-marker patterns and the exact exempt paths (R1)
│   ├── nextest.toml                  Profiles: default, ci (retries = 0, fail-fast = false)
│   └── tools.toml                    Pinned versions of cargo tools used by CI
├── .github/
│   ├── dependabot.yml                Cargo + Actions updates, weekly
│   └── workflows/
│       ├── ci.yml                    Gate on stable: fmt, clippy, nextest, doctests, hack, deny, xtask
│       ├── msrv.yml                  Build + tests on 1.94.1
│       ├── services.yml              PostgreSQL 15–19, MySQL 8.4 and 9.x, MongoDB replica set + standalone
│       ├── platforms.yml             Linux, macOS, Windows: paths, binaries, Cargo dispatch
│       └── release.yml               release-plz + trusted publishing to crates.io
│
├── contracts/                        Single source of truth for every format (R6, R10)
│   ├── README.md                     Supported format numbers and the compatibility promise
│   ├── migration-file.v1.schema.json TOML migration file, format 1
│   ├── seeder-file.v1.schema.json    Declarative seeder, format 1
│   ├── config.v1.schema.json         migrater.toml, format 1
│   ├── report.v1.schema.json         --output json
│   ├── runner-protocol.v1.md         Native runner: argv, stdin/stdout JSON frames, exit codes
│   ├── exit-codes.toml               Code, name, meaning (generates migrater-cli/src/exit.rs)
│   └── history/                      Migrater's own bookkeeping tables, as internal migrations
│       ├── sqlite/
│       │   ├── 0001_bookkeeping.up.sql
│       │   └── 0001_bookkeeping.down.sql
│       ├── postgres/
│       │   ├── 0001_bookkeeping.up.sql
│       │   └── 0001_bookkeeping.down.sql
│       ├── mysql/
│       │   ├── 0001_bookkeeping.up.sql
│       │   └── 0001_bookkeeping.down.sql
│       └── mongodb/
│           └── 0001_bookkeeping.json  Collections, validators and indexes
│
├── crates/
│   ├── migrater-schema/
│   │   ├── Cargo.toml
│   │   ├── README.md
│   │   └── src/
│   │       ├── lib.rs                Re-exports only
│   │       ├── ident.rs              Identifier (1–63 ASCII, portable), SchemaError, Result
│   │       ├── types.rs              ColumnType, DefaultValue, Decimal precision/scale, ForeignKeyAction
│   │       ├── operation.rs          #[non_exhaustive] Operation: tables, columns, indexes, constraints, raw SQL, documents
│   │       ├── table.rs              Schema, TableBuilder, ColumnBuilder (create)
│   │       ├── alter.rs              AlterTableBuilder (add, rename, change, drop column; constraints)
│   │       ├── index.rs              IndexBuilder (unique, composite, concurrent hint)
│   │       ├── document.rs           Collection, field validators, document indexes (MongoDB)
│   │       ├── validate.rs           Incompatible-modifier checks shared by builder, files and macros
│   │       └── canonical.rs          Encoder: canonical bytes for checksums (exhaustive matches)
│   │
│   ├── migrater-core/
│   │   ├── Cargo.toml
│   │   ├── README.md
│   │   ├── src/
│   │   │   ├── lib.rs                Re-exports only
│   │   │   ├── error.rs              Error enum with #[source] chains, FailureKind, ReadRefused
│   │   │   ├── config/
│   │   │   │   ├── mod.rs            ResolvedConfig (immutable, shared as Arc)
│   │   │   │   ├── load.rs           Discovery (--config, MIGRATER_CONFIG, parent walk) and format 1 parsing
│   │   │   │   ├── resolve.rs        Precedence: overrides > MIGRATER_* > file > defaults, then validation
│   │   │   │   └── policy.rs         ExecutionPolicy (R8 guards, lock_wait, out-of-order)
│   │   │   ├── context.rs            RunContext, RunMetadata
│   │   │   ├── observe.rs            MigrationObserver trait, no-op and tracing observers
│   │   │   ├── id/
│   │   │   │   ├── mod.rs
│   │   │   │   ├── version.rs        14-digit UTC Version (D19)
│   │   │   │   ├── name.rs           Symbolic name: [a-z][a-z0-9_]{0,62}
│   │   │   │   ├── batch.rs          Batch (positive i64)
│   │   │   │   ├── checksum.rs       "sha256:v1:<hex>" over canonical bytes (M10)
│   │   │   │   └── run.rs            RunId (time-ordered, for the journal)
│   │   │   ├── migration.rs          Change, Migration, MigrationMeta, TransactionMode, Reversibility, Revision
│   │   │   ├── registry.rs           Registry, compile() to plain operations
│   │   │   ├── source/
│   │   │   │   ├── mod.rs            Source trait: anything that yields migrations
│   │   │   │   ├── discover.rs       Directory scan: names, pairs, orphans, duplicates across formats
│   │   │   │   ├── decode.rs         Bytes → text: strip one UTF-8 BOM, refuse other encodings (M10)
│   │   │   │   ├── toml.rs           Format 1 loader (strict fields; shorthand and explicit forms; drafts)
│   │   │   │   └── sql.rs            <version>_<name>.up.sql/.down.sql + header directives
│   │   │   ├── plan/
│   │   │   │   ├── mod.rs            Plan, Step, Direction
│   │   │   │   ├── graph.rs          Kahn ordering, tie-breaks, cycle paths
│   │   │   │   ├── forward.rs        Pending steps, out-of-order policy
│   │   │   │   ├── rollback.rs       Batch selection, inverse plan, dependents check (D18)
│   │   │   │   └── drift.rs          Edited, missing, interrupted, unknown rows
│   │   │   ├── engine/
│   │   │   │   ├── mod.rs            Migrator<State>, Unvalidated, Validated, Planned
│   │   │   │   ├── execute.rs        Lock, recheck, run steps by transaction mode
│   │   │   │   ├── rollback.rs       Execute inverse plans and refresh
│   │   │   │   ├── fresh.rs          Inventory-driven rebuild (D17)
│   │   │   │   ├── recover.rs        Reconcile ambiguous steps against observed schema
│   │   │   │   └── baseline.rs       Adopt an existing database after verified comparison
│   │   │   ├── driver/
│   │   │   │   ├── mod.rs            Driver, Session (with close), Tx (generic, associated types)
│   │   │   │   ├── store.rs          HistoryStore, JournalStore, SchemaInspector traits
│   │   │   │   ├── dynamic.rs        DynDriver, DynSession, DynTx + blanket impls (M8)
│   │   │   │   └── capability.rs     Capabilities per backend and per operation
│   │   │   ├── history.rs            Snapshot, AppliedRow
│   │   │   ├── journal.rs            JournalEntry, Phase (intent, outcome)
│   │   │   ├── inventory.rs          Managed objects for fresh
│   │   │   ├── lock.rs               LockPolicy (wait, poll interval), LockOutcome
│   │   │   ├── guard.rs              Environment, destructive-command guard (R8)
│   │   │   ├── seed.rs               Seeder, SeedMeta, RerunPolicy
│   │   │   ├── secret.rs             Secret, RedactedTarget
│   │   │   ├── target.rs             Target: backend kind, redacted display, project scope
│   │   │   └── report.rs             ExecutionReport, StepReport (serde, schema-checked)
│   │   └── tests/
│   │       ├── planning.rs           Graphs, ties, cycles, drift (property tests)
│   │       ├── checksum.rs           Stability, CRLF, every field changes the hash
│   │       └── sources.rs            TOML and SQL loaders against contracts/ schemas
│   │
│   ├── migrater-macros/
│   │   ├── Cargo.toml                [lib] proc-macro = true
│   │   ├── src/
│   │   │   ├── lib.rs                Entry points only
│   │   │   ├── facade.rs             ::migrater path via proc-macro-crate (M4)
│   │   │   ├── meta.rs               Shared parser + expansion for derive and attribute (M3)
│   │   │   └── schema.rs             schema! parser, expands to TableBuilder calls (M5)
│   │   └── tests/
│   │       ├── ui.rs                 trybuild driver
│   │       └── ui/
│   │           ├── pass/             derive, attribute, schema!, renamed crate
│   │           └── fail/             *.rs + *.stderr for every diagnostic
│   │
│   ├── migrater-sql/
│   │   ├── Cargo.toml                features: sqlite, postgres, mysql
│   │   ├── src/
│   │   │   ├── lib.rs                cfg-gated re-exports
│   │   │   ├── render/
│   │   │   │   ├── mod.rs            Dialect trait: quote, type map, DDL per Operation
│   │   │   │   ├── sqlite.rs
│   │   │   │   ├── postgres.rs
│   │   │   │   └── mysql.rs
│   │   │   ├── bookkeeping.rs        Internal migrations from contracts/history (include_str!)
│   │   │   ├── sqlite/
│   │   │   │   ├── mod.rs            Driver, Session, Tx
│   │   │   │   ├── read.rs           Side-effect-free read strategy by header and sidecars (D1)
│   │   │   │   ├── rebuild.rs        12-step table rebuild (D5)
│   │   │   │   └── inspect.rs        sqlite_schema + pragma_table_info
│   │   │   ├── postgres/
│   │   │   │   ├── mod.rs
│   │   │   │   ├── lock.rs           Polling advisory lock (D8)
│   │   │   │   ├── outside_tx.rs     Concurrent index path + indisvalid check (D10)
│   │   │   │   └── inspect.rs        information_schema + pg_catalog
│   │   │   └── mysql/
│   │   │       ├── mod.rs
│   │   │       ├── lock.rs           GET_LOCK polling (D13)
│   │   │       └── inspect.rs
│   │   └── tests/
│   │       ├── sqlite.rs             Contract suite + SQLite specifics
│   │       ├── postgres.rs           Contract suite + PostgreSQL specifics (service required)
│   │       └── mysql.rs              Contract suite + MySQL specifics (service required)
│   │
│   ├── migrater-nosql/
│   │   ├── Cargo.toml                feature: mongodb
│   │   ├── src/
│   │   │   ├── lib.rs
│   │   │   └── mongodb/
│   │   │       ├── mod.rs            Driver, Session, Tx
│   │   │       ├── lease.rs          Lease with fencing token (D15)
│   │   │       ├── render.rs         Document operations → commands
│   │   │       ├── reconcile.rs      Compare listCollections/listIndexes with intent
│   │   │       └── inspect.rs
│   │   └── tests/
│   │       └── mongodb.rs            Replica set and standalone (services required)
│   │
│   ├── migrater/
│   │   ├── Cargo.toml                features: default = ["sqlite", "macros"]; sqlite, postgres, mysql, mongodb, macros
│   │   ├── src/
│   │   │   ├── lib.rs                Facade re-exports; extern crate self as migrater
│   │   │   ├── prelude.rs            Change, Migration (derive), Registry, Schema, Result, register_migrations!, schema!
│   │   │   ├── register.rs           register_migrations! (macro_rules!, $crate paths)
│   │   │   ├── database.rs           Database: connect(ResolvedConfig), inspector(), migrator(registry), status()
│   │   │   ├── backend.rs            connect(url) → Box<dyn DynDriver>; actionable error for a disabled feature
│   │   │   └── embed.rs              Embedded API taking the application's pool
│   │   └── tests/
│   │       ├── lifecycle.rs          End-to-end on SQLite (see §16)
│   │       ├── users.toml            Same users table as the Rust and macro forms
│   │       └── features.rs           Behaviour with each feature set
│   │
│   ├── migrater-cli/
│   │   ├── Cargo.toml                [[bin]] cargo-db
│   │   ├── src/
│   │   │   ├── lib.rs                run(args) → ExitCode
│   │   │   ├── args.rs               clap definitions, injected-word stripping (C1), --output vs --format (C3)
│   │   │   ├── exit.rs               † from contracts/exit-codes.toml
│   │   │   ├── overrides.rs          Maps parsed arguments onto core's Overrides; no config logic of its own
│   │   │   ├── commands/
│   │   │   │   ├── init.rs
│   │   │   │   ├── make.rs           make:migration, make:seeder
│   │   │   │   ├── validate.rs
│   │   │   │   ├── status.rs
│   │   │   │   ├── migrate.rs
│   │   │   │   ├── rollback.rs       migrate:rollback, migrate:refresh
│   │   │   │   ├── fresh.rs
│   │   │   │   ├── recover.rs
│   │   │   │   ├── baseline.rs
│   │   │   │   ├── inspect.rs        schema:inspect
│   │   │   │   ├── debug.rs          debug-migrations
│   │   │   │   └── seed.rs
│   │   │   ├── generate/
│   │   │   │   ├── clock.rs          Unique UTC versions (bump on collision)
│   │   │   │   ├── templates.rs      Embedded templates (TOML, SQL pair, Rust module, seeder)
│   │   │   │   └── registry_file.rs  Maintains src/migrations/registry.rs between markers
│   │   │   ├── launcher.rs           Starts the native runner: protocol v1, argument arrays, depth guard (R8)
│   │   │   ├── guard.rs              Prints target + affected objects; applies R8 guards
│   │   │   └── output/
│   │   │       ├── human.rs
│   │   │       └── json.rs           report.v1
│   │   ├── src/bin/
│   │   │   └── cargo_db.rs           A few lines: run(args_os())
│   │   └── tests/
│   │       ├── cli.rs                assert_cmd: exit codes, stdout/stderr split, --output json
│   │       ├── cmd/                  trycmd cases (*.toml + expected output)
│   │       └── install.rs            cargo install --root <tmp>, then real `cargo db` from outside the workspace
│   │
│   ├── migrater-testkit/             publish = false
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── contract.rs           One suite every driver must pass (D1–D18)
│   │       ├── fixtures.rs           Loads fixtures/ projects into temp dirs
│   │       ├── services.rs           Service URLs from env; fail (not skip) in CI (R9)
│   │       ├── crash.rs              Fault points: before/after DDL, before/after journal
│   │       ├── observe.rs            Independent connection: tables, rows, history, journal
│   │       └── fsdiff.rs             Directory snapshots for read-only guarantees (D1)
│   │
│   └── xtask/                        publish = false
│       ├── Cargo.toml
│       └── src/
│           ├── main.rs               Subcommands below
│           ├── forbid.rs             Banned markers, read from .config/forbid.toml (R1)
│           ├── boundaries.rs         Crate edges from cargo metadata (R3)
│           ├── ledger.rs             Edges only to done crates; done rows have evidence (R2)
│           ├── contracts.rs          Regenerate † files; fail on drift
│           ├── services.rs           Start/stop local servers for development
│           └── release.rs            Preflight: package, install, run developer contract
│
├── fixtures/
│   ├── java-forge/                   Users, forms, posts translated from the Java libraries (step 01)
│   │   ├── expected.toml             Expected schema, dependencies, batches and reverse order
│   │   └── migrations/
│   ├── projects/
│   │   ├── toml-only/
│   │   ├── sql-only/
│   │   ├── mixed/                    native + TOML + SQL in one project
│   │   ├── native/                   init --format rust output, compiled in CI
│   │   └── no-manifest/              no Cargo.toml anywhere up the tree
│   └── regressions/                  The prototype's seven cases, one folder each
│
├── examples/                         publish = false, built in CI
│   ├── standalone/                   Declarative project driven only by the CLI
│   ├── native-runner/                Project-local runner from init --format rust
│   ├── axum-app/                     Embedded start-up migration with the app's pool
│   └── actix-app/
│
└── docs/
    ├── MIGRATER_MASTER_PROMPT.md
    ├── MIGRATER_IMPLEMENTATION_GUIDE.md
    ├── migrater-build-rules.md
    ├── implementation/
    │   └── ledger.md                 Status and evidence per item and crate (R2)
    ├── adr/
    │   ├── 0000-template.md
    │   └── 0001-…                    See §17
    ├── research/                     Dated research notes behind this guide
    └── user/
        ├── quickstart.md
        ├── commands.md
        ├── configuration.md
        ├── formats.md
        ├── rust-api.md
        ├── recovery.md
        ├── baseline.md
        ├── ci-and-production.md
        └── backends/
            ├── sqlite.md
            ├── postgres.md
            ├── mysql.md
            └── mongodb.md
```

### 5.1 Ledger format

`docs/implementation/ledger.md` starts like this and grows one row at a time:

```markdown
| Unit | Scope | Status | Evidence | Tests added |
|---|---|---|---|---|
| crate: migrater-schema | crates/migrater-schema | done | gate @ 3f2c1ab | ident, table, canonical |
| 01 | fixtures/java-forge, fixtures/regressions | done | gate @ 9d0e44c | fixtures::java_forge_* |
| 02 | workspace bootstrap | in-progress | — | — |
| 03 | Cargo entry points | absent | — | — |
```

`xtask ledger` fails when a `done` row has no evidence, or when `Cargo.toml` contains an edge to a crate whose row is `absent`.

### 5.2 A user project

```
my-app/
├── migrater.toml
└── database/
    ├── migrations/
    │   ├── 20261217000100_create_users.toml
    │   ├── 20261217000200_create_posts.up.sql
    │   └── 20261217000200_create_posts.down.sql
    └── seeders/
        └── demo_users.toml
```

With `init --format rust`, `database/` also holds a runner crate:

```
database/runner/
├── Cargo.toml                        depends on migrater with the backends in use
└── src/
    ├── main.rs                       migrater::runner::main(registry::all()); accepts depth unset or 1 (R8)
    └── migrations/
        ├── mod.rs
        ├── registry.rs               Maintained by make:migration between marker comments
        ├── m20261217000100_create_users.rs
        └── m20261217000200_create_posts.rs
```

---

## 6. Domain model

### 6.1 Identity

| Type | Rule | Why |
|---|---|---|
| `Version` | `YYYYMMDDHHMMSS`, a real UTC date and time, stored as `i64` | Fixed width makes numeric, text and time order agree (D19); `i32` would overflow |
| `Name` | `[a-z][a-z0-9_]{0,62}`, unique per project | Starts with a letter, so a reference is unambiguously a name or a version |
| `Batch` | Positive `i64`, one per `migrate` run that applies something | Rollback unit |
| `Checksum` | `sha256:v1:<64 hex>` over canonical bytes, after decoding (one UTF-8 BOM stripped, other encodings refused) | Self-describing; can evolve; a BOM or CRLF never changes identity (M10) |
| `Revision` | Free string, required for native migrations that run opaque code (`Operation::Custom`) | Their behaviour cannot be hashed; the author bumps the revision when it changes |
| `RunId` | Time-ordered unique id | Ties journal rows to one run |

### 6.2 Migrations

- `Change` gives the `up` and `down` operation lists. The schema-level `Result` defaults to `()`, so both `-> Result` and the earlier plan's `-> Result<()>` compile.
- `Migration` gives `MigrationMeta`: version, name, `depends_on` (names or versions), `priority` (tie-break only, not hashed), `transaction` (`Required`, `Preferred`, `Disabled`), `draft` (not hashed) and `irreversible` (`None` or `Some(reason)`, hashed).
- Every migration is in exactly one of three states, checked before any plan is made (implemented and tested in the slice):

| State | Marked by | `up` | `down` | Can run? |
|---|---|---|---|---|
| **Draft** | `draft = true` | may be empty | may be empty | Never. `migrate` refuses with exit 3 and names every draft; `validate` and `status` list drafts as warnings |
| **Reversible** | nothing | non-empty | non-empty | Yes, and it can be rolled back |
| **Irreversible** | `irreversible = "reason"` | non-empty | must be empty | Yes; any rollback that reaches it is refused before the first write (D18) |

  Errors: a finished migration with an empty `up` side (`EmptyUp`), an empty `down` side without `irreversible` (`MissingDown`), or `irreversible` together with down operations (`DownOnIrreversible`). Generators always write drafts (rule R1).
- `FileMigration` implements both traits, so files and Rust code meet in one `Registry`.

### 6.3 Operations

`Operation` is `#[non_exhaustive]` and matched exhaustively inside `migrater-schema` (R4). Full set by the end of step 07 and step 21:

- **Tables:** `CreateTable`, `DropTable`, `RenameTable`.
- **Columns:** `AddColumn`, `RenameColumn`, `ChangeColumn` (type, nullability, default), `DropColumn`.
- **Keys and constraints:** `AddPrimaryKey` (composite), `AddUnique`, `AddForeignKey` (`on_delete`, `on_update`: cascade, restrict, set null, set default, no action), `AddCheck`, `DropConstraint`.
- **Indexes:** `CreateIndex` (unique, composite, `concurrently` hint), `DropIndex`.
- **Escape hatches:** `RawSql { sql, backends, owns: Vec<ObjectRef> }`, where `owns` declares created objects for fresh (D17), and `Custom { revision }`, native code only.
- **Documents (MongoDB):** `CreateCollection { validator }`, `DropCollection`, `RenameCollection`, `CreateDocumentIndex`, `DropDocumentIndex`, `SetValidator`, `UpdateDocuments { filter, update, inverse }`.

Column types: `Integer`, `BigInteger`, `String(n)` (1–65 535), `Text`, `Decimal { precision, scale }`, `Boolean`, `Timestamp` (UTC), `Date`, `Uuid`, `Json`, `Binary`. A type a backend cannot represent is a **validation** error naming the backend, never a render-time panic.

### 6.4 Planning

1. **Order:** Kahn's algorithm. Among ready nodes, higher `priority` first, then lower version. Discovery order never matters (tested with shuffled input).
2. **Errors with a path:** duplicate version or name, missing dependency, self-dependency, and cycles printed as `a -> c -> b -> a`.
3. **Drift against history:** edited (checksum differs), missing definition (row without migration), interrupted (journal `intent` without `outcome`), and out-of-order (pending version lower than the highest applied). Out-of-order is refused unless `--allow-out-of-order` is passed, and `status` labels it.
4. **Forward plan:** pending steps in order, one new batch.
5. **Rollback plan:** the last N batches in **recorded** order (`ordinal` descending), each step's down list. Refused whole if any step is irreversible, its down part was edited, or an applied migration outside the selection depends on one inside it (D18).

### 6.5 Typestate engine

`Migrator<Unvalidated>::new(config, registry, driver, snapshot)` → `.validate()?` → `Migrator<Validated>` → `.plan()?` → `Migrator<Planned>` → `.preview()` (read-only) or `.execute().await?`, which consumes it. Rollback uses `.plan_rollback(steps)?`, which returns `Migrator<Planned>` with an inverse plan. The verified code is in §16.3.

---

## 7. Bookkeeping tables and the journal

Created by internal migrations from `contracts/history/` the first time a run **writes** (never by a read, D1). All live in the target database, prefixed `_migrater_`, and are scoped by `project` so two projects can share one database.

| Table | One row per | Key columns |
|---|---|---|
| `_migrater_meta` | internal migration | `internal_version`, `applied_at` |
| `_migrater_history` | currently applied user migration | `project`, `version`, `name`, `checksum`, `down_checksum`, `batch`, `ordinal`, `applied_at`, `duration_ms`, `run_id`, `tool_version` |
| `_migrater_journal` | event (append-only) | `id`, `run_id`, `project`, `version`, `direction`, `step`, `phase` (`intent`, `outcome`), `result` (`ok`, `failed`, `ambiguous`), `at`, `detail` |
| `_migrater_objects` | managed object | `project`, `kind`, `schema_name`, `object_name`, `created_by_version` |
| `_migrater_seeds` | applied seeder | `project`, `name`, `checksum`, `applied_at`, `run_count` |
| `_migrater_lock` | lease (SQLite non-transactional steps, MongoDB) | `project`, `owner`, `token`, `expires_at` |

SQLite form of `contracts/history/sqlite/0001_bookkeeping.up.sql` (abridged to two tables; the full file defines all six):

```sql
CREATE TABLE _migrater_history (
    project       TEXT    NOT NULL,
    version       INTEGER NOT NULL,
    name          TEXT    NOT NULL,
    checksum      TEXT    NOT NULL CHECK (checksum LIKE 'sha256:v1:%'),
    down_checksum TEXT    NOT NULL,
    batch         INTEGER NOT NULL CHECK (batch > 0),
    ordinal       INTEGER NOT NULL,
    applied_at    TEXT    NOT NULL,
    duration_ms   INTEGER NOT NULL,
    run_id        TEXT    NOT NULL,
    tool_version  TEXT    NOT NULL,
    PRIMARY KEY (project, version),
    UNIQUE (project, name),
    UNIQUE (project, ordinal)
) STRICT;

CREATE TABLE _migrater_journal (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id    TEXT    NOT NULL,
    project   TEXT    NOT NULL,
    version   INTEGER NOT NULL,
    direction TEXT    NOT NULL CHECK (direction IN ('up', 'down', 'recover', 'baseline', 'fresh')),
    step      INTEGER NOT NULL,
    phase     TEXT    NOT NULL CHECK (phase IN ('intent', 'outcome')),
    result    TEXT        CHECK (result IN ('ok', 'failed', 'ambiguous')),
    at        TEXT    NOT NULL,
    detail    TEXT
) STRICT;
```

The matching `.down.sql` drops them in reverse order, and both directions are tested (R6). `detail` never holds connection strings or bound values (R8).

**Writing rules:**
- **Transactional step:** journal `intent`, the operations, the history row and journal `outcome` all in the run's one transaction.
- **Non-transactional step (D9):** commit `intent`, run **one** statement, commit `outcome` (and the history row when the migration's last step completes). A crash between the two leaves `intent` alone, which planning reports as *interrupted*.

---

## 8. Execution lifecycle

```
plan ─► open dedicated session ─► acquire lock (poll ≤ lock_wait) ─► reread snapshot ═ plan's? ──no──► StalePlan (exit 4)
                                                                          │ yes
                                     ┌────────────────────────────────────┘
                                     ▼
          for each step, by its mode after capability negotiation:
          ├─ transactional ─► BEGIN ─► ops ─► history + journal ─► COMMIT (retry COMMIT on busy, never rerun)
          └─ journaled     ─► intent ─► one statement ─► outcome ─► next statement …
                                     ▼
                   release lock ─► close session and await it ─► report
```

**Capability negotiation** happens before the first write. For each step the driver answers, per operation, whether it can run inside a transaction. A step marked `Required` that contains an operation needing to run outside one is refused with zero writes. `Preferred` falls back to journaled execution. `Disabled` always journals.

**SQLite batching:** SQLite DDL is transactional, so a whole `migrate` batch runs in one `BEGIN IMMEDIATE` transaction. Either the whole batch lands or none of it. This is what the reference slice implements and tests (§16).

**PostgreSQL batching:** one transaction per migration, so a failure stops the batch with earlier migrations kept, and the report says which. Steps containing concurrent index operations are journaled per statement.

**Failure handling:**

| Situation | What Migrater does | Exit |
|---|---|---|
| Transactional step fails | Awaits rollback explicitly, reports migration and operation index | 1 |
| Journaled statement fails cleanly | Writes `outcome = failed`, stops | 1 |
| Crash or connection loss mid-statement | Leaves `intent`; next run refuses until `recover` | 5 |
| Lock not acquired within `lock_wait` | Writes nothing | 4 |
| Snapshot changed under the lock (another runner won) | Writes nothing | 4 |
| Read-only command cannot read without side effects | Reads and writes nothing (D1) | 8 |
| Cancelled (Ctrl-C) | Stops at the next safe point, then rolls back or writes `outcome = ambiguous` | 1 or 5 |

Every error carries a `FailureKind`, and only the kind decides the exit code and whether a retry is safe (D20):

| `FailureKind` | Meaning | Exit |
|---|---|---|
| `Validation` | Invalid request, migrations, drafts or drift. Nothing written | 3 |
| `Contention` | Lock or lease not acquired in time, or history changed first. Nothing written | 4 |
| `TransactionAborted` | A transactional step failed and was rolled back | 1 |
| `StepFailed` | A journaled step failed cleanly; `outcome = failed` recorded | 1 |
| `Database` | The database reported an error outside a step | 1 |
| `AmbiguousOutcome` | Connection lost or process stopped inside a journaled step | 5 |
| `RecoveryRequired` | Planning found an interrupted step from an earlier run | 5 |
| `Refused` | A destructive-command guard said no | 6 |
| `Configuration` | Missing, ambiguous or invalid configuration, or a backend not compiled in | 7 |
| `ReadRefused` | A read-only command could not read without side effects | 8 |

The slice implements `Validation`, `Contention`, `TransactionAborted`, `Database` and `ReadRefused`. The rest arrive with the items that can produce them (R4).

**`recover`** reads the journal, inspects the actual schema, and offers exactly one of: `--resume` (the step's remaining statements, when the observed schema shows the interrupted statement either fully applied or not at all), `--mark-applied` or `--mark-rolled-back` (records the observed state after showing a diff and asking for `--confirm`). Each action writes a `recover` journal row naming the operator's choice.

---

## 9. Backend playbooks

### 9.1 SQLite (step 13)

- **Reads follow the D1 strategy table**: inspect the header (byte 18 is 2 in WAL mode) and the `-wal`, `-shm` and `-journal` files before opening; then use a read-only open, an `immutable` open with a before-and-after check, or refuse with exit 8. Never `immutable` while sidecars exist: it misses committed changes in the `-wal` file. Never a plain read-only open of a WAL database without sidecars: it creates them. Both behaviours were reproduced, and the slice implements and tests this strategy (`read_mode` in §16.9).
- Write path: dedicated connection, `busy_timeout` from `lock_wait`, `foreign_keys = ON`, `BEGIN IMMEDIATE` (D4).
- History tables use `STRICT`.
- `String(n)` renders as `TEXT CHECK (length(col) <= n)`, because SQLite ignores `VARCHAR(n)`. `Boolean` renders as `INTEGER CHECK (col IN (0, 1))`.
- Native `ALTER` support on 3.53.x: `RENAME TABLE`, `RENAME COLUMN`, `ADD COLUMN` (with the manual's limits), `DROP COLUMN`, and `SET/DROP NOT NULL` (3.53.0 and later). Everything else, including `ADD UNIQUE`, `ADD FOREIGN KEY`, a type change and a default change, goes through `rebuild.rs` (D5). Detect the library version at connect time and choose per operation.
- `VACUUM` and journal-mode changes cannot run in a transaction: journaled, under a `_migrater_lock` lease.

### 9.2 PostgreSQL (step 19)

- Supported majors on 2026-12-18: **15, 16, 17, 18, 19** (14 is out of support). CI runs all five.
- Lock key: the first 8 bytes of `sha256("migrater:" + project + target)` as `i64`. Poll `pg_try_advisory_lock` every 250 ms in autocommit (D8).
- Migrations run with `SET LOCAL lock_timeout` (default 5 s) and `SET LOCAL statement_timeout` when configured (D11).
- Identity columns: `BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY`.
- Schema-qualified identifiers when `schema` is set on the connection; `search_path` is never relied on for bookkeeping tables.
- Outside-transaction operations (`CREATE/DROP INDEX CONCURRENTLY`, `ALTER TYPE … ADD VALUE` on older majors, `REINDEX CONCURRENTLY`): one statement per call, journaled; after each concurrent build, query `pg_index` for `NOT indisvalid` and fail with recovery guidance if found (D10).
- Connection loss loses the session lock; the next statement fails, the run stops, and the journal shows where.

### 9.3 MySQL (step 20)

- Test on MySQL 8.4 LTS and the current 9.x innovation release.
- Lock: `GET_LOCK('migrater:<16 hex>', 0)` polled; `RELEASE_LOCK` and connection close on every path (D13).
- Every migration with DDL is journaled one statement at a time (D14); a migration with only DML may be transactional.
- Types: `BIGINT AUTO_INCREMENT PRIMARY KEY`, `VARCHAR(n)` with `utf8mb4`, `TINYINT(1)` for booleans, `DATETIME(6)` UTC for timestamps.
- Set `lock_wait_timeout` for the session from config so metadata-lock waits are bounded.
- Refuse a connection without TLS unless explicitly allowed, which also keeps `mysql-rsa` unnecessary (R5, R8).

### 9.4 MongoDB (step 21)

- Driver 3.11.0 supports MongoDB 4.4 and later. Test a replica set and a standalone server.
- Bookkeeping collections mirror the SQL tables with JSON Schema validators from `contracts/history/mongodb/`.
- Lease (D15). `$$NOW` is an aggregation variable, so the expiry filter must use `$expr`. MongoDB refuses `$expr` in an upsert's query (code 224, reproduced on 8.3.13), so renewal and takeover use this call **without** upsert, and a missing lease is created by a second call with `upsert: true` and the filter `{ _id: project, owner: { $exists: false } }` (ADR 0019):

  ```js
  db._migrater_lock.findOneAndUpdate(
    { _id: project,
      $or: [ { owner: me },
             { $expr: { $lt: ["$expires_at", "$$NOW"] } } ] },
    [ { $set: {
          token: { $cond: [ { $eq: ["$owner", me] }, "$token", { $add: [ { $ifNull: ["$token", 0] }, 1 ] } ] },
          owner: me,
          expires_at: { $add: ["$$NOW", ttlMillis] } } } ],
    { returnDocument: "after", writeConcern: { w: "majority" } })
  ```

  On the creating upsert, a duplicate-key error means another runner holds an unexpired lease: poll until `lock_wait`, then exit 4. Every journal and history write is conditional on the lease still holding this run's `token`: inside a transaction on replica sets, as a check then a write on standalone servers. Renew at a third of the lease time; on failure to renew, stop before the next step. **Status:** proved against MongoDB 8.3.13, replica set and standalone, by the service suite.
- Transactions only on replica sets, and only for data changes or index creation on collections created in the same transaction (D16). Everything else is journaled and **idempotent**: before creating, check `listIndexes`/`listCollections`; after a takeover, reconcile before continuing.
- SQL operations (`RawSql`, foreign keys) are refused at validation with the backend named.

---

## 10. Macros and the native Rust API

### 10.1 The four forms

| Form | Kind | Expands to |
|---|---|---|
| `#[derive(Migration)]` + `#[migration(version = …, …)]` | derive with helper | `impl Migration` (metadata only) |
| `#[migrater::migration(version = …, …)]` | attribute | The item unchanged + `impl Migration` |
| `schema! { create users { … } }` | function-like | `Schema::table("users", |t| { … })` → `Result<Operation>` |
| `register_migrations![A, B, C]` | `macro_rules!` | `Registry::default().with(A).with(B).with(C)` |

Keys for both metadata forms: `version` (required, 14 digits), `name` (default: the type name in snake case, `CreateHTTPLogs` → `create_http_logs`), `depends_on` (`"x"` or `["x", "y"]`), `priority`, `transactional` (`true` → `Required`, `false` → `Disabled`, absent → `Preferred`), `irreversible = "reason"` (a non-empty reason), `draft = true`, `revision = "…"`. Unknown keys are compile errors that list the accepted keys.

### 10.2 Acceptance example (compiles and passes against the reference slice)

```rust
use migrater::prelude::*;

#[derive(Migration)]
#[migration(version = 20261217000100)]
pub struct CreateUsers;

impl Change for CreateUsers {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table("users", |table| {
            table.id();
            table.string("name").not_null();
            table.string("email").unique().not_null();
            table.string("password").not_null();
            table.boolean("active").default(true);
            table.timestamps();
        })
    }

    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table("users")
    }
}

#[migrater::migration(version = 20261217000200, depends_on = "create_users", transactional = true)]
pub struct CreatePosts;

impl Change for CreatePosts {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table("posts", |table| {
            table.id();
            table.big_integer("user_id").references("users", "id");
        })
    }

    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table("posts")
    }
}

let users = schema! {
    create users {
        id: BigInt [primary, auto_increment],
        name: String(255) [required],
        email: String(255) [unique, required],
        password: String(255) [required],
        active: Boolean [default(true)],
        timestamps
    }
};
```

The test `builder_macro_and_toml_agree` asserts that this macro output, the builder output and `users.toml` are the same `Operation`.

### 10.3 Diagnostics pinned by compile-fail tests

Each was produced against the reference slice on Rust 1.97:

| Input | Error |
|---|---|
| `Migrator::new(…).execute()` | E0599 `no method named execute … for Migrator<Unvalidated>`; note: found for `Migrator<Planned>` |
| Executing one plan twice | E0382 use of moved value |
| `table.varchar::<0>("a")` | E0080 `varchar length must be 1 to 65535` (const assertion, at build time) |
| `#[migration(version = 202612170001)]` | `version must be a UTC timestamp of 14 digits, YYYYMMDDHHMMSS`, on the literal |
| Derive and attribute on one type | `use the derive or the attribute, not both` |
| `schema!` with `id` twice | `column id is declared twice`, on the second `id` |
| Derive without `impl Change` | E0277 `the trait bound Z: Change is not satisfied` |
| Helper above derive, attribute in scope | E0659 + `legacy_derive_helpers` |
| `irreversible = " "` | `say why the migration cannot be reversed`, on the string |
| A misspelt key such as `revsion` | `unknown key; expected version, name, depends_on, priority, transactional, draft, irreversible or revision` |

### 10.4 Native runner protocol (step 23)

- `init --format rust` generates `database/runner/` (§5.2). `migrater.toml` gets `[runner] command = ["cargo", "run", "--quiet", "--manifest-path", "database/runner/Cargo.toml", "--"]` or a prebuilt binary path.
- Two roles, so the recursion guard never blocks the first legitimate start (rule R8):

  | Role | `MIGRATER_RUNNER_DEPTH` on entry | Behaviour |
  |---|---|---|
  | **Launcher** (`cargo db`) | unset | Starts the runner with an argument array and `MIGRATER_RUNNER_DEPTH=1` |
  | Launcher | set to anything | Refuses with exit 7: it is running inside a runner |
  | **Runner** | `1` | Runs, as the child of a launcher |
  | Runner | unset | Runs, started directly by a person; acts as its own launcher and starts no other process |
  | Runner | any other value | Refuses |

  A nested launch (migration code that calls `cargo db`) always meets a launcher that sees depth 1 and refuses. Tests cover all five rows.
- The launcher also sets `MIGRATER_RUNNER_PROTOCOL=1`, passes the resolved target **by reference** (the variable name, never the URL), and reads newline-delimited JSON frames (`hello`, `plan`, `step`, `report`, `error`) defined in `contracts/runner-protocol.v1.md`.
- A runner reporting a different protocol number is refused with an upgrade message.
- The registry file is maintained between `// migrater:registry:start` and `// migrater:registry:end` markers with `toml_edit`-style surgical edits. Hand-written code outside the markers is preserved, which a test checks byte for byte.

---

## 11. Command-line interface

### 11.1 Commands

Each command appears in `--help` only once it works end to end (R4, C2).

| Command | Writes? | Guards | Behaviour |
|---|---|---|---|
| `init [--backend B] [--format toml\|sql\|rust]` | files | exclusive create | Writes `migrater.toml` and directories. Refuses to overwrite. |
| `make:migration <name> [--format toml\|sql\|rust]` | files | exclusive create | A **draft** with a unique UTC version (bumps a second on collision), in the project's format unless `--format` says otherwise |
| `make:seeder <name> [--format …]` | files | exclusive create | A draft seeder |
| `migrate:validate [--offline]` | no | D1 | Registry, graph, capabilities; with a connection, history drift too. Drafts are warnings |
| `migrate:status` | no | D1 | Pending, applied (batch, time), edited, missing, interrupted, out of order, drafts |
| `migrate [--dry-run] [--seed] [--allow-out-of-order]` | yes | lock | Applies pending migrations as one batch; second run writes nothing |
| `migrate:rollback [--steps N] [--dry-run] --confirm` | yes | R8 | Undo the last N batches (default 1) |
| `migrate:refresh [--seed] [--dry-run] --confirm` | yes | R8 | All downs in reverse recorded order, then all ups |
| `migrate:fresh [--seed] [--dry-run] --confirm` | yes | R8, D17 | Inventory-driven drop, history reset, replay |
| `recover [--resume\|--mark-applied\|--mark-rolled-back] --confirm` | yes | R8 | Resolves interrupted steps (§8) |
| `baseline --version V --confirm` | yes | R8 | Records verified existing objects as applied up to V |
| `schema:inspect` | no | — | Actual tables, columns, indexes and constraints (or collections and indexes) |
| `debug-migrations` | no | — | Discovery, ordering, capabilities and history, all redacted |
| `seed [name] [--rerun] [--dry-run]` | yes | lock | Registered seeders in dependency order |

Global flags: `--config PATH`, `--connection NAME`, `--path DIR`, `--output human|json`, `--verbose`, `--lock-wait DURATION`, `--no-color`.

`--output` is the shape of what a command prints. `--format` only exists on `init` and `make:*`, where it is the format of the files written, so `cargo db init --format rust --output json` is unambiguous (rule C3).

### 11.2 Exit codes (`contracts/exit-codes.toml`)

| Code | Name | Meaning |
|---|---|---|
| 0 | `ok` | Done (including "nothing to do") |
| 1 | `execution_failed` | A step failed and was rolled back or recorded as failed |
| 2 | `usage` | Bad arguments (clap's own code) |
| 3 | `refused_plan` | Validation or drift: edited, missing, cycle, out of order, drafts present |
| 4 | `contention` | Lock or lease not acquired within `lock_wait`, or history changed by another runner first |
| 5 | `recovery_required` | An interrupted or ambiguous step must be resolved with `recover` |
| 6 | `refused_guard` | Destructive command without `--confirm`, or a forbidden environment |
| 7 | `configuration` | Missing, ambiguous or invalid configuration; backend feature not compiled in; launcher started inside a runner |
| 8 | `read_refused` | A read-only command could not read without creating or changing something; nothing was read or written (D1) |

### 11.3 Cargo dispatch (verified)

There is one command, `cargo db`, installed as the single binary `cargo-db`. Cargo runs `cargo db migrate` as `cargo-db db migrate` (checked on Cargo 1.97). The parser removes exactly one leading `db`, so `cargo-db migrate` also works and `cargo-db db db migrate` is rejected. Help text shows the usage as `cargo db <COMMAND>`. Verified from the slice: success exits 0, an unknown subcommand exits 2, `--steps 0` is rejected by the parser, and `cargo mg` now reports "no such command".

---

## 12. Configuration and file formats

### 12.1 `migrater.toml` (format 1)

```toml
format = 1
project = "shop"                       # scopes bookkeeping rows
default_connection = "local"
migrations = "database/migrations"     # relative to this file
seeders = "database/seeders"
migration_format = "toml"              # what make:migration writes: toml or sql

[connections.local]
backend = "sqlite"
path = "var/dev.db"                    # SQLite only; relative to this file
environment = "development"
allow_destructive = true

[connections.production]
backend = "postgres"
url_env = "DATABASE_URL"               # by reference only (R8)
environment = "production"
allow_destructive = false
lock_wait = "30s"
statement_lock_timeout = "5s"
schema = "public"
```

- Unknown keys are errors (`deny_unknown_fields`). A `url` key with a literal URL is rejected with a message to use `url_env` or `url_file`.
- **Discovery:** `--config`, else `MIGRATER_CONFIG`, else walk up from the working directory to the filesystem root looking for `migrater.toml`. Two candidates in one directory (for example `migrater.toml` and `.migrater.toml`) is an error.
- **Precedence:** command-line flags > `MIGRATER_*` environment variables > the file > built-in defaults.
- **One pipeline.** Discovery, precedence and validation are implemented once, in `migrater-core::config`, and produce an immutable `ResolvedConfig` shared as `Arc` (§4.5). The CLI only turns its arguments into `Overrides`; an embedded application calls the same pipeline. There is no second place that reads `migrater.toml`.
- All relative paths resolve against the directory of the chosen config file, never the working directory.

### 12.2 TOML migration file (format 1)

Explicit form, verified by the slice's `users.toml`:

```toml
format = 1
version = 20261217000100
name = "create_users"

[[up]]
op = "create_table"
table = "users"
columns = [
  { name = "id", type = "id" },
  { name = "name", type = "string", required = true },
  { name = "email", type = "string", unique = true, required = true },
  { name = "password", type = "string", required = true },
  { name = "active", type = "boolean", default = true },
]
timestamps = true

[[down]]
op = "drop_table"
table = "users"
```

Shorthand form for one table, carried over from the prototype. The loader expands it to the explicit form, and the `down` is the inverse `drop_table`:

```toml
format = 1
version = 20251201005633
table = "users"

[columns]
id = "id"
name = "string!"          # ! = required
email = "string!unique"
active = "boolean=true"
timestamps = true
```

Other keys: `depends_on`, `priority`, `transaction = "required" | "preferred" | "disabled"`, `irreversible = "reason"`, `draft = true`, `backends = ["postgres"]`. `up` and `down` default to empty lists, which only a draft or (for `down`) an irreversible migration may leave empty (§6.2).

What `cargo db make:migration add_phone_to_users` writes. It is complete and valid, and it can never run until the `draft` line is removed:

```toml
# Generated by cargo db make:migration. Fill in up and down, then delete
# the draft line. Until then `migrate` refuses to run and lists this file.
format = 1
version = 20261218110000
name = "add_phone_to_users"
draft = true

up = []
down = []
```

All migration and seeder files are read as bytes and decoded first: one leading UTF-8 byte-order mark is removed, and UTF-16 or invalid UTF-8 is refused (rule M10).

### 12.3 SQL pairs

`20261217000300_add_phone.up.sql` with `20261217000300_add_phone.down.sql`. Optional header directives in the first comment lines:

```sql
-- migrater: depends_on = ["create_users"]
-- migrater: transaction = "disabled"
-- migrater: backends = ["postgres"]
-- migrater: owns = ["index:users_phone_idx"]
```

A generated pair starts with `-- migrater: draft = true`. An orphan `.up.sql` without `.down.sql` requires `-- migrater: irreversible = "reason"`. A duplicate version across TOML, SQL and native sources is an error at discovery. SQL bodies, including dollar-quoted PostgreSQL function bodies, are passed through unchanged; only CRLF is normalised for the checksum.

---

## 13. Testing strategy

| Layer | Tool | What it proves |
|---|---|---|
| Unit | `cargo nextest` | Identity rules, builders, encoder, parser edge cases |
| Property | `proptest` | Ordering is a valid topological order and stable under shuffling; checksum changes when any hashed field changes and only then |
| Contract suite | `migrater-testkit::contract` | Every driver passes D1–D18 against a real server |
| Compile-pass / compile-fail | `trybuild` | Macro output and diagnostics; typestate misuse (§10.3) |
| Doctests | `cargo test --doc` | Every public example compiles (nextest skips these) |
| CLI | `assert_cmd`, `trycmd`, `insta` | Exit codes, stdout/stderr split, `--output json` against its schema, redaction, launcher depth guard |
| Install | `cargo install --root $TMP` | Real `cargo db` from a directory with no `Cargo.toml` |
| Concurrency | two processes, independent observer | Exactly one applies; the other gets contention or stale plan |
| Crash recovery | `testkit::crash` fault points + `kill -9` | Interrupted steps detected; `recover` reconciles correctly |
| Feature matrix | `cargo hack --feature-powerset` | Every combination builds; a missing backend gives exit 7 |
| Upgrade | Fixtures from the previous release | New versions read old bookkeeping tables and checksums |

### 13.1 The seven prototype regressions (fixtures/regressions)

1. `status` is read-only, and applying twice is idempotent.
2. Rollback undoes the latest batch only.
3. A failing second create leaves no partial schema or history.
4. A failed fresh on SQLite preserves data.
5. Changed or missing history is rejected.
6. Unmanaged tables are protected from fresh.
7. Duplicate versions are rejected.

### 13.2 Extra acceptance tests from the research

- CRLF, LF and BOM copies of a file hash equally, because decoding strips the BOM before parsing; a changed string literal does not (implemented: `byte_order_marks_and_crlf_do_not_change_identity`, `line_endings_do_not_change_identity_but_content_does`).
- Every row of the D1 SQLite read table leaves the directory listing and file contents unchanged, and the WAL-with-sidecars row sees changes not yet checkpointed (implemented: `reads_create_no_files_in_any_journal_mode`, `reads_see_changes_still_in_the_wal_file`, `unsafe_reads_are_refused_not_attempted`).
- After a run reports success, its connection is closed: no WAL sidecar files remain when no other connection is open (D2).
- Drafts are refused by `migrate` and listed by `status`; a finished migration without a down side or `irreversible` is refused (implemented: `drafts_and_missing_down_sides_never_run`).
- The launcher and runner depth table in §10.4, all five rows.
- A failed run frees the lock immediately, even with a pool still open.
- A cancelled waiter holds no lock afterwards.
- A rollback that reaches an irreversible migration refuses before any change.
- An edited down part makes rollback refuse.
- A late-merged lower version is labelled and refused, and applied with `--allow-out-of-order`.
- `fresh` with the environment unset and no `--confirm` refuses (exit 6).
- A SQLite rebuild of a parent table keeps `ON DELETE CASCADE` children (D5 regression; reproduced twice, independently: switching foreign keys off inside the transaction left 0 child rows and `foreign_key_check` reported nothing).
- A PostgreSQL concurrent index build with a second runner waiting completes and stays valid (D8 regression).

---

## 14. Continuous integration and release

**`ci.yml`** (every push and pull request, Linux, latest stable): the R11 gate plus `cargo doc --no-deps` with `RUSTDOCFLAGS=-D warnings`, and `cargo build --examples`.
**`msrv.yml`**: `cargo +1.94.1 nextest run --workspace --all-features --locked`.
**`services.yml`**: matrix PostgreSQL 15–19 × MySQL 8.4 and 9.x × MongoDB (replica set, standalone), using service containers and `MIGRATER_TEST_*_URL`. Any required suite that cannot connect fails the job (R9).
**`platforms.yml`**: Linux, macOS and Windows run the CLI tests, the install test and path tests (spaces, non-ASCII, `\` separators).
**Security:** `cargo deny check` (advisories, bans, licences `MIT OR Apache-2.0` compatible). Pin third-party Actions to full commit SHAs.
**Release (`release.yml`):**
- `release-plz` opens a release pull request with versions and changelog.
- On merge, publish with `cargo publish --workspace`, available since Rust 1.90. It publishes in dependency order but is **not atomic**, so the workflow verifies every crate afterwards and can resume.
- crates.io trusted publishing needs `id-token: write` and the official auth action. The **first release of each crate is manual**, so plan it for all seven published crates.
- Afterwards, `xtask release verify` installs `migrater-cli` from crates.io into a clean root and runs the developer contract (step 32) with `cargo db`.

---

## 15. Ordered build checklist (01–32)

Work top to bottom. An item is `done` only when its code, tests, user docs and gate evidence are in the ledger (R2). Each item names its **Done when** evidence. Items already proven by the reference slice (§16) are marked ✦: port the slice code, then extend it to the full scope.

### Stage A: foundations

**Bootstrap contract.** Nothing may be checked before the tool that checks it exists, so item 01 builds the workspace *and* `xtask` before anything else. Until item 01 is done, the gate is `cargo fmt --check`, `cargo clippy` and `cargo test` alone; from item 01 on, it is the full R11 gate.

**01. ✦ Bootstrap the workspace and its checks.** Unpack the reference slice (§16) as the starting tree. Add the remaining members to reach nine, `[workspace.dependencies]`, `[workspace.lints]` (§16.1), `rust-toolchain.toml`, `rustfmt.toml`, `clippy.toml`, `deny.toml`, `.gitattributes`, `.config/forbid.toml` (patterns and exact exempt paths, rule R1), the ledger, ADRs 0001–0013 (§17), `xtask` with `forbid`, `boundaries` and `ledger`, and the CI workflows.
*Done when:* a clean checkout passes the full R11 gate, including `xtask forbid` with the three governing documents exempt and nothing else; `cargo metadata` shows only the §R3 edges; the slice's tests still pass.

**02. Capture existing behaviour as fixtures.** Read the Forge Java command factory, generator, migration contract, history and discovery utilities, dependency resolver and sample migrations. Write `fixtures/java-forge/` (users, forms, posts) with expected schema, dependencies, batches and reverse order, and `fixtures/regressions/` for the seven cases (§13.1). Fix the Java issues in the translation: one migrations directory, `--steps N` meaning N batches, no MySQL-only statements in `fresh`, one connection for execution and history.
*Done when:* fixtures load in a test, contain no credentials, live paths or Java runtime dependency, and `xtask forbid` passes.

**03. ✦ Prove the Cargo entry point.** One parser and one small binary, `cargo-db`, with injected-word stripping (C1) and the `--output` and `--format` split (C3).
*Done when:* `tests/install.rs` installs into a temporary root and, from a directory without `Cargo.toml`, checks help (usage reads `cargo db`), version, an unknown command (exit 2), colon syntax, and that `cargo mg` is not installed.

**04. Resolve a project consistently.** §12.1 as one pipeline in `migrater-core::config`: discovery, precedence, relative-path anchoring, named connections, environment overrides, unknown-key rejection, `ResolvedConfig`, `ExecutionPolicy`, `Secret` and `RedactedTarget`. The CLI only maps arguments onto `Overrides`.
*Done when:* tests cover nested directories, missing config (exit 7), two candidates, spaces in paths, and a planted password absent from every output.

**05. Offline initialisation and generation.** `init` and `make:migration` for TOML (default `database/migrations/`), unique UTC versions with collision bump, exclusive creation, name validation, path-traversal rejection.
*Done when:* two migrations generated in the same second both exist and load once each as drafts; `migrate` refuses them with exit 3 and `status` lists them; removing the `draft` line and filling in both sides makes them plan.

### Stage B: domain and planning

**06. ✦ Public domain model.** `Version`, `Name`, `Batch`, `Checksum`, `Revision`, `RunId`; `Change` and `Migration`; `MigrationMeta` with `reversible`; typed errors with source chains.
*Done when:* tests cover invalid values, bounds, leap days, duplicate ids and names.

**07. ✦ Schema builder.** Full `Operation` set for tables, columns, indexes and constraints (§6.3); `varchar::<N>` with a const check, plus `string_len` checked at run time; incompatible-modifier rules in `validate.rs`.
*Done when:* const and dynamic forms produce identical operations; every incompatible pair is rejected; compile-fail for `varchar::<0>`.

**08. ✦ Standalone definitions.** TOML format 1 (explicit and shorthand), SQL pairs with header directives, irreversible markers, backend restrictions, discovery across formats.
*Done when:* the users fixture from TOML equals the builder's operations; orphans, cross-format duplicates and unknown keys are rejected; dollar-quoted SQL is preserved.

**09. ✦ Reproducible identity.** Canonical encoding (§16.5) of metadata, dependencies, transaction mode, reversibility, revision, and both directions; `down_checksum` stored separately; CRLF normalisation only.
*Done when:* property tests show every hashed field changes the checksum; the same input gives the same checksum on Linux, macOS and Windows CI; priority does not change it.

**10. ✦ Deterministic planning.** §6.4 in full, including out-of-order policy, interrupted detection and the rollback dependents check.
*Done when:* shuffled discovery gives one order; cycle paths print; multi-batch reversal uses recorded `ordinal` order.

**11. ✦ Typestate.** §6.5 with private state fields and `plan_rollback`.
*Done when:* trybuild rejects premature execution, a forged `Planned` and a reused plan.

**12. ✦ Asynchronous driver boundary.** Generic traits with `Tx<'s>` borrowing the session, boxed-future mirrors with blanket impls (§16.2), capability model.
*Done when:* one contract test runs through both generic and dynamic dispatch; a compile-fail test shows a transaction cannot outlive its session; cancellation and timeout tests leave no lock.

### Stage C: SQLite end to end

**13. ✦ SQLite and bookkeeping.** Bookkeeping internal migrations from `contracts/history/sqlite`, renderer (D6, `CHECK` for strings and booleans), inspection, rebuild path (D5), lock lease for non-transactional steps.
*Done when:* reads against an empty directory create nothing (fsdiff); history survives reopening; the D5 cascade regression passes.

**14. Read-only CLI workflows.** `migrate:validate`, `migrate:status`, `schema:inspect`, `debug-migrations` and `--dry-run` previews on the real loader and SQLite driver; all drift reported in one run.
*Done when:* missing database, read-only file, edited file, absent tables and interrupted history each give the documented output, with no change on disk; every row of the D1 SQLite table is tested, including refusal with exit 8.

**15. ✦ Atomic apply.** `migrate` per §8 on SQLite.
*Done when:* two competing processes apply once; a failing second statement leaves nothing; a cancel mid-run leaves nothing; a rerun writes nothing.

**16. Rollback and refresh.** §6.4 step 5 and §8, with the journal as audit trail.
*Done when:* three batches with `--steps 2`; excessive counts refused; irreversible and edited-down refusals; foreign keys respected; failure halfway through a down leaves the prior state.

**17. Guarded fresh.** Inventory from created objects and `owns` declarations; guards (R8, D17).
*Done when:* a failed transactional fresh restores data; unmanaged objects and unset environment refuse; every guard tested through the installed `cargo db`.

**18. Recoverable non-transactional execution.** Capability negotiation, `Required`/`Preferred`/`Disabled`, journaled steps (D9), `recover`.
*Done when:* injected crashes before and after DDL and before and after journal writes are detected and reconciled; blind retries are blocked.

### Stage D: more backends

**19. PostgreSQL.** §9.2 in full; contract suite on 15–19.
*Done when:* contention, connection loss, multiple schemas, the D8 concurrent-index regression and recovery pass on a real server.

**20. MySQL.** §9.3 in full.
*Done when:* a failing second DDL statement, an interrupted fresh, lock loss and reconciliation pass on 8.4 and 9.x, and the report states exactly what persisted.

**21. Document operations and MongoDB.** Document `Operation`s, TOML and Rust builders for them, §9.4 in full.
*Done when:* replica set and standalone pass; stale leases, concurrent runners, transaction restrictions and refusal of SQL-only operations are tested.

**22. Feature isolation.** Additive `sqlite`, `postgres`, `mysql`, `mongodb` and `macros` features forwarded through the facade and the CLI; a driver-free library build; the default CLI install includes all four drivers.
*Done when:* `cargo hack` passes; dependency trees are inspected per feature; a disabled backend yields exit 7 with the feature to enable.

### Stage E: the Rust experience

**23. Native migrations without macros.** Hand-written `impl Change` and `impl Migration`, the embedded API, `init --format rust`, Rust `make:migration`, the runner protocol (§10.4).
*Done when:* a renamed dependency, an application workspace, a prebuilt runner and a no-compiler standalone run all pass; recursion is refused.

**24. ✦ Derive.** §10.1 with default naming, spans and renamed-crate support.
**25. ✦ Attribute macro.** Same parser (M3), preserves the item, rejects double declaration.
**26. ✦ Schema macro.** Every column type and modifier; equivalence with builder and TOML; compile-fail with spans.
**27. ✦ Declarative registration.** `register_migrations!` with `$crate`, trailing commas, empty registry, plus the generator-maintained registry file.
*Done when (24–27):* §10.3 table fully pinned with trybuild; equivalence tests pass; a mixed native/TOML/SQL project plans correctly.

**28. Seeders.** Rust, TOML, SQL and document seeders; dependencies; rerun policy; previews; `--seed`; separate seed history.
*Done when:* duplicate prevention, deliberate reruns, missing prerequisites and a seed failure after migrations commit are reported clearly.

### Stage F: finish and ship

**29. Reporting and failure handling.** Structured `ExecutionReport`; human and `--output json` output (report.v1); verbose diagnostics; durations, lock waits, partial progress; every `FailureKind` mapped to its exit code; `MigrationObserver` events for progress and tracing.
*Done when:* stdout/stderr separation, redaction, broken connections and cancellation tests pass, each `FailureKind` is produced by a test and exits with its code, and an observer cannot change a run's outcome.

**30. Adoption.** `examples/standalone`, `native-runner`, `axum-app` and `actix-app`; the Java translation guide; `baseline`.
*Done when:* baseline records only verified objects, preserves rows, and refuses mismatches and ambiguous legacy history.

**31. Compatibility suite.** Everything in §13 on MSRV and stable, three operating systems, all service versions, with supported versions recorded in `docs/user/backends/*.md`.
*Done when:* CI is green across the matrix and no required suite can skip silently.

**32. Package and release.** Names, licences, docs, changelog, format compatibility notes; dry-run publish against an isolated registry; first manual release of each crate, then trusted publishing.
*Done when:* a clean machine runs `cargo install migrater-cli`, gets exactly one binary, `cargo-db`, and the developer contract below passes.

### Developer contract (the end-to-end acceptance script)

```sh
cargo db init --backend sqlite --format toml
cargo db make:migration create_users_table
# Fill in up and down, then delete the `draft = true` line.
cargo db migrate:validate
cargo db migrate --dry-run
cargo db migrate
cargo db migrate:status --output json
cargo db schema:inspect
cargo db make:seeder demo_users
# Fill in the seeder, then delete its `draft = true` line.
cargo db seed
cargo db migrate:rollback --steps 1 --confirm
cargo db migrate
cargo db migrate:refresh --confirm
cargo db migrate:fresh --confirm
```

---

## 16. Reference slice: verified code

A thin vertical slice was built and tested to prove the hard parts of this design before writing it down. It was first built on 2026-12-18 and updated the same day after the review (revision 2).

**What it proves:**
- the workspace lint policy;
- the typestate engine;
- the generic plus dynamic driver layering, with an awaited session close;
- deterministic planning with cycle paths;
- draft, reversible and irreversible states;
- canonical checksums with byte-order-mark decoding;
- failure classification;
- the SQLite driver with `BEGIN IMMEDIATE` and the side-effect-free read strategy (D1);
- all four macro forms, including through a renamed dependency;
- the single `cargo db` entry point.

**Gate result (Rust 1.97.0, SQLx 0.9.1, SQLite 3.53.1):**
- `cargo fmt --check` clean;
- `cargo clippy --all-targets -D warnings` clean;
- **19 tests passing**: 15 end-to-end lifecycle tests plus 4 unit tests. The WAL tests were repeated 8 times with no failure.

**Where it is:** the slice is the file `migrater-reference-slice.tar.gz`, delivered beside these three documents. It is not inside them, which is why a reviewer who has only the documents will not find it. Checklist item 01 unpacks it as the starting tree of the repository. After that the repository is the source of truth and the archive is no longer needed.

**What it is not:** the slice is the **seed** for items marked ✦, not a finished part. It covers only `CreateTable`, `DropTable` and `RawSql`, and only SQLite. The code below is copied from it unchanged.

### 16.1 Workspace manifest and lint policy

```toml
[workspace]
resolver = "3"
members = ["crates/*"]

[workspace.package]
version = "0.1.0"
edition = "2024"
rust-version = "1.94.1"
license = "MIT OR Apache-2.0"

[workspace.dependencies]
migrater-schema = { path = "crates/migrater-schema", version = "0.1.0" }
migrater-core = { path = "crates/migrater-core", version = "0.1.0" }
migrater-macros = { path = "crates/migrater-macros", version = "0.1.0" }
migrater-sql = { path = "crates/migrater-sql", version = "0.1.0", default-features = false }
migrater = { path = "crates/migrater", version = "0.1.0", default-features = false }
clap = { version = "4.6", features = ["derive"] }
proc-macro-crate = "3.5"
proc-macro2 = "1"
quote = "1"
serde = { version = "1", features = ["derive"] }
sha2 = "0.11"
sqlx = { version = "0.9.1", default-features = false, features = ["runtime-tokio"] }
syn = { version = "3", features = ["full"] }
tempfile = "3"
thiserror = "2"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
toml = "1.2"

[workspace.lints.rust]
unsafe_code = "forbid"
unused_must_use = "deny"

[workspace.lints.clippy]
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
todo = "deny"
unimplemented = "deny"
dbg_macro = "deny"
print_stdout = "deny"
print_stderr = "deny"
```

### 16.2 Driver traits: generic for drivers, boxed for run-time selection

```rust
use std::future::Future;
use std::pin::Pin;

use migrater_schema::Operation;

use crate::{Checksum, DriverError, Step, Version};

type Outcome<T> = std::result::Result<T, DriverError>;
type Boxed<'a, T> = Pin<Box<dyn Future<Output = Outcome<T>> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedRow {
    pub version: Version,
    pub name: String,
    pub checksum: Checksum,
    pub batch: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    pub applied: Vec<AppliedRow>,
}

/// One database. Implemented once per backend.
pub trait Driver: Send + Sync {
    type Session: Session;
    /// Must not create the database, the history table or a lock.
    fn read_snapshot(&self) -> impl Future<Output = Outcome<Snapshot>> + Send;
    /// A single connection, owned by this run until it is dropped.
    fn session(&self) -> impl Future<Output = Outcome<Self::Session>> + Send;
}

pub trait Session: Send {
    /// Borrows the session, so a transaction cannot outlive its connection
    /// and a second one cannot start while the first is open.
    type Tx<'s>: Tx
    where
        Self: 's;
    /// Takes the write lock before returning.
    fn begin_locked(&mut self) -> impl Future<Output = Outcome<Self::Tx<'_>>> + Send;
    /// Closes the connection and waits for it. Dropping would only close it
    /// in the background, after the caller has reported success.
    fn close(self) -> impl Future<Output = Outcome<()>> + Send;
}

pub trait Tx: Send {
    fn snapshot(&mut self) -> impl Future<Output = Outcome<Snapshot>> + Send;
    fn execute(&mut self, operation: &Operation) -> impl Future<Output = Outcome<()>> + Send;
    fn record(&mut self, step: &Step, batch: i64) -> impl Future<Output = Outcome<()>> + Send;
    fn commit(self) -> impl Future<Output = Outcome<()>> + Send;
    fn rollback(self) -> impl Future<Output = Outcome<()>> + Send;
}

/// Object-safe mirror for choosing a backend at run time. Blanket
/// implementations keep it out of driver code.
pub trait DynDriver: Send + Sync {
    fn read_snapshot(&self) -> Boxed<'_, Snapshot>;
    fn session(&self) -> Boxed<'_, Box<dyn DynSession>>;
}

pub trait DynSession: Send {
    fn begin_locked(&mut self) -> Boxed<'_, Box<dyn DynTx + '_>>;
    fn close<'a>(self: Box<Self>) -> Boxed<'a, ()>
    where
        Self: 'a;
}

pub trait DynTx: Send {
    fn snapshot(&mut self) -> Boxed<'_, Snapshot>;
    fn execute<'a>(&'a mut self, operation: &'a Operation) -> Boxed<'a, ()>;
    fn record<'a>(&'a mut self, step: &'a Step, batch: i64) -> Boxed<'a, ()>;
    fn commit<'a>(self: Box<Self>) -> Boxed<'a, ()>
    where
        Self: 'a;
    fn rollback<'a>(self: Box<Self>) -> Boxed<'a, ()>
    where
        Self: 'a;
}

impl<D: Driver> DynDriver for D
where
    D::Session: 'static,
{
    fn read_snapshot(&self) -> Boxed<'_, Snapshot> {
        Box::pin(Driver::read_snapshot(self))
    }

    fn session(&self) -> Boxed<'_, Box<dyn DynSession>> {
        Box::pin(async move {
            let session = Driver::session(self).await?;
            Ok(Box::new(session) as Box<dyn DynSession>)
        })
    }
}

impl<S: Session> DynSession for S {
    fn begin_locked(&mut self) -> Boxed<'_, Box<dyn DynTx + '_>> {
        Box::pin(async move {
            let tx = Session::begin_locked(self).await?;
            Ok(Box::new(tx) as Box<dyn DynTx + '_>)
        })
    }

    fn close<'a>(self: Box<Self>) -> Boxed<'a, ()>
    where
        Self: 'a,
    {
        Box::pin(Session::close(*self))
    }
}

impl<T: Tx> DynTx for T {
    fn snapshot(&mut self) -> Boxed<'_, Snapshot> {
        Box::pin(Tx::snapshot(self))
    }
    fn execute<'a>(&'a mut self, operation: &'a Operation) -> Boxed<'a, ()> {
        Box::pin(Tx::execute(self, operation))
    }
    fn record<'a>(&'a mut self, step: &'a Step, batch: i64) -> Boxed<'a, ()> {
        Box::pin(Tx::record(self, step, batch))
    }
    fn commit<'a>(self: Box<Self>) -> Boxed<'a, ()>
    where
        Self: 'a,
    {
        Box::pin(Tx::commit(*self))
    }
    fn rollback<'a>(self: Box<Self>) -> Boxed<'a, ()>
    where
        Self: 'a,
    {
        Box::pin(Tx::rollback(*self))
    }
}
```

### 16.3 Typestate engine, with the session closed on every path

```rust
use crate::driver::{DynSession, DynTx};
use crate::migration::Compiled;
use crate::{DynDriver, Error, Plan, Registry, Result, Snapshot, Version, plan};

/// State fields are private, so only a transition below can produce a state.
pub struct Unvalidated {
    registry: Registry,
}
pub struct Validated {
    ordered: Vec<Compiled>,
}
pub struct Planned {
    plan: Plan,
}

pub struct Migrator<State> {
    driver: Box<dyn DynDriver>,
    snapshot: Snapshot,
    state: State,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub batch: Option<i64>,
    pub applied: Vec<Version>,
}

impl Migrator<Unvalidated> {
    pub fn new(registry: Registry, driver: impl DynDriver + 'static, snapshot: Snapshot) -> Self {
        Self {
            driver: Box::new(driver),
            snapshot,
            state: Unvalidated { registry },
        }
    }

    pub fn validate(self) -> Result<Migrator<Validated>> {
        let ordered = plan::order(self.state.registry.compile()?)?;
        Ok(Migrator {
            driver: self.driver,
            snapshot: self.snapshot,
            state: Validated { ordered },
        })
    }
}

impl Migrator<Validated> {
    pub fn plan(self) -> Result<Migrator<Planned>> {
        let plan = plan::pending(&self.state.ordered, &self.snapshot)?;
        Ok(Migrator {
            driver: self.driver,
            snapshot: self.snapshot,
            state: Planned { plan },
        })
    }
}

impl Migrator<Planned> {
    /// What a dry run prints. Reading it changes nothing.
    pub fn preview(&self) -> &Plan {
        &self.state.plan
    }

    /// Consumes the plan, so the same plan cannot run twice.
    pub async fn execute(self) -> Result<Report> {
        let plan = self.state.plan;
        if plan.steps.is_empty() {
            return Ok(Report {
                batch: None,
                applied: Vec::new(),
            });
        }
        let mut session = self.driver.session().await.map_err(Error::Driver)?;
        let outcome = locked(session.as_mut(), &plan, &self.snapshot).await;
        // Closed on every path, and awaited, before anything is reported.
        let closed = session.close().await.map_err(Error::Driver);
        outcome?;
        closed?;
        let applied = plan.steps.iter().map(|step| step.version).collect();
        Ok(Report {
            batch: Some(plan.batch),
            applied,
        })
    }
}

/// Lock, recheck, apply and commit, or roll back. Rollback is awaited on
/// purpose: dropping the transaction would only queue it.
async fn locked(session: &mut dyn DynSession, plan: &Plan, planned_from: &Snapshot) -> Result<()> {
    let mut tx = session.begin_locked().await.map_err(Error::Driver)?;
    match apply(tx.as_mut(), plan, planned_from).await {
        Ok(()) => tx.commit().await.map_err(Error::Driver),
        Err(error) => {
            tx.rollback().await.map_err(Error::Driver)?;
            Err(error)
        }
    }
}

async fn apply(tx: &mut dyn DynTx, plan: &Plan, planned_from: &Snapshot) -> Result<()> {
    if tx.snapshot().await.map_err(Error::Driver)? != *planned_from {
        return Err(Error::StalePlan);
    }
    for step in &plan.steps {
        for (operation, body) in step.operations.iter().enumerate() {
            tx.execute(body).await.map_err(|source| Error::Operation {
                migration: step.name.clone(),
                operation: operation + 1,
                source,
            })?;
        }
        tx.record(step, plan.batch).await.map_err(Error::Driver)?;
    }
    Ok(())
}
```

### 16.4 Errors and failure classification

```rust
use crate::Version;

pub type Result<T, E = Error> = std::result::Result<T, E>;
/// Drivers box their native error, so core never names a driver type.
pub type DriverError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("`{0}` is not a valid version: expected 14 digits, YYYYMMDDHHMMSS")]
    InvalidVersion(u64),
    #[error("version {0} is declared by both `{1}` and `{2}`")]
    DuplicateVersion(Version, String, String),
    #[error("two migrations are named `{0}`")]
    DuplicateName(String),
    #[error("`{migration}` depends on `{dependency}`, which is not registered")]
    MissingDependency {
        migration: String,
        dependency: String,
    },
    #[error("dependency cycle: {}", .0.join(" -> "))]
    Cycle(Vec<String>),
    #[error("`{0}` was applied and then edited; restore it or add a new migration")]
    Edited(String),
    #[error("`{0}` is recorded as applied but its definition is missing")]
    MissingDefinition(String),
    #[error("history changed after planning; plan again")]
    StalePlan,
    #[error("draft migrations cannot run: {}; finish them and remove `draft = true`", .0.join(", "))]
    Draft(Vec<String>),
    #[error("`{0}` has no up operations")]
    EmptyUp(String),
    #[error("`{0}` has no down operations; add them or declare `irreversible = \"reason\"`")]
    MissingDown(String),
    #[error("`{0}` is declared irreversible but has down operations")]
    DownOnIrreversible(String),
    #[error("source file is not UTF-8 text: {0}")]
    Encoding(String),
    #[error("migration file is invalid")]
    File(#[from] toml::de::Error),
    #[error(transparent)]
    Schema(#[from] migrater_schema::SchemaError),
    #[error("`{migration}` failed at operation {operation}")]
    Operation {
        migration: String,
        operation: usize,
        #[source]
        source: DriverError,
    },
    #[error("database error")]
    Driver(#[source] DriverError),
}

/// How a failure may be handled. The CLI maps each kind to one exit code;
/// nothing else decides whether a retry is safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FailureKind {
    /// The request or the migrations are invalid. Nothing was written.
    Validation,
    /// Another runner holds the lock or changed history first. Nothing was written.
    Contention,
    /// A transactional step failed and was rolled back.
    TransactionAborted,
    /// A read-only command could not read without side effects. Nothing was read or written.
    ReadRefused,
    /// The database reported an error outside a step.
    Database,
}

impl Error {
    pub fn kind(&self) -> FailureKind {
        match self {
            Self::Driver(source) if source.is::<ReadRefused>() => FailureKind::ReadRefused,
            Self::Driver(_) => FailureKind::Database,
            Self::StalePlan => FailureKind::Contention,
            Self::Operation { .. } => FailureKind::TransactionAborted,
            _ => FailureKind::Validation,
        }
    }
}

/// Returned by a driver that would have to create or change something to read.
#[derive(Debug, thiserror::Error)]
#[error("read refused: {0}")]
pub struct ReadRefused(pub String);
```

### 16.5 Canonical encoding and checksums

```rust
use crate::{Column, ColumnType, DefaultValue, Operation};

/// Byte encoding behind checksums. The matches are exhaustive, so a new
/// variant does not compile until someone decides how it is encoded.
#[derive(Debug, Default)]
pub struct Encoder(Vec<u8>);

impl Encoder {
    /// Length-prefixed, so `("ab", "c")` never equals `("a", "bc")`.
    pub fn text(&mut self, value: &str) {
        self.0.extend((value.len() as u64).to_le_bytes());
        self.0.extend(value.as_bytes());
    }

    pub fn list<T>(&mut self, items: &[T], each: impl Fn(&mut Self, &T)) {
        self.0.extend((items.len() as u64).to_le_bytes());
        items.iter().for_each(|item| each(self, item));
    }

    pub fn operation(&mut self, operation: &Operation) {
        match operation {
            Operation::CreateTable(table) => {
                self.text("create_table");
                self.text(table.name.as_str());
                self.list(&table.columns, Self::column);
            }
            Operation::DropTable(name) => {
                self.text("drop_table");
                self.text(name.as_str());
            }
            Operation::RawSql(sql) => {
                self.text("raw_sql");
                // Git may rewrite line endings on Windows; the SQL is the same.
                self.text(&sql.replace("\r\n", "\n"));
            }
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    fn column(&mut self, column: &Column) {
        self.text(column.name.as_str());
        match column.ty {
            ColumnType::Integer => self.text("integer"),
            ColumnType::BigInteger => self.text("big_integer"),
            ColumnType::String(len) => self.text(&format!("string:{len}")),
            ColumnType::Text => self.text("text"),
            ColumnType::Boolean => self.text("boolean"),
            ColumnType::Timestamp => self.text("timestamp"),
        }
        let flags = [
            column.nullable,
            column.unique,
            column.primary,
            column.auto_increment,
        ];
        self.0.extend(flags.map(u8::from));
        match &column.default {
            None => self.text("none"),
            Some(DefaultValue::CurrentTimestamp) => self.text("now"),
            Some(DefaultValue::Boolean(value)) => self.text(&format!("boolean:{value}")),
            Some(DefaultValue::Integer(value)) => self.text(&format!("integer:{value}")),
            Some(DefaultValue::Text(value)) => self.text(&format!("text:{value}")),
        }
        let key: Vec<&str> = column
            .references
            .iter()
            .flat_map(|key| [key.table.as_str(), key.column.as_str()])
            .collect();
        self.list(&key, |out, part| out.text(part));
    }
}
```

```rust
use std::fmt;

use migrater_schema::Encoder;
use sha2::{Digest, Sha256};

use crate::migration::{Compiled, TransactionMode};

/// Bump only together with a migration path for recorded checksums.
const FORMAT: &str = "migrater-checksum-v1";
/// Stored with every row, so a later format can be told apart.
const PREFIX: &str = "sha256:v1:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checksum(String);

impl Checksum {
    pub fn from_stored(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Hashes what a migration means. `draft` is left out: a draft never runs., never the SQL a driver renders from it.
    /// Priority is left out: it only breaks ties between pending migrations.
    pub(crate) fn of(migration: &Compiled) -> Self {
        let meta = &migration.meta;
        let mut out = Encoder::default();
        out.text(FORMAT);
        out.text(&meta.version.to_string());
        out.text(&meta.name);
        out.list(&meta.depends_on, |out, reference| out.text(reference));
        out.text(match meta.transaction {
            TransactionMode::Required => "required",
            TransactionMode::Preferred => "preferred",
            TransactionMode::Disabled => "disabled",
        });
        match &meta.irreversible {
            None => out.text("reversible"),
            Some(reason) => out.text(&format!("irreversible:{reason}")),
        }
        out.list(&migration.up, Encoder::operation);
        out.list(&migration.down, Encoder::operation);
        let digest = Sha256::digest(out.into_bytes());
        let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        Self(format!("{PREFIX}{hex}"))
    }
}

impl fmt::Display for Checksum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use migrater_schema::Operation;

    use super::*;
    use crate::{MigrationMeta, Version};

    fn compiled(sql: &str, irreversible: Option<&str>) -> Compiled {
        Compiled {
            meta: MigrationMeta {
                version: Version::new(20_261_218_000_000).unwrap(),
                name: "m".into(),
                depends_on: Vec::new(),
                priority: 0,
                transaction: TransactionMode::Preferred,
                draft: false,
                irreversible: irreversible.map(str::to_owned),
            },
            up: vec![Operation::RawSql(sql.into())],
            down: Vec::new(),
        }
    }

    #[test]
    fn line_endings_do_not_change_identity_but_content_does() {
        let lf = Checksum::of(&compiled("SELECT 1;\nSELECT 'a';", None));
        assert_eq!(
            lf,
            Checksum::of(&compiled("SELECT 1;\r\nSELECT 'a';", None))
        );
        assert_ne!(lf, Checksum::of(&compiled("SELECT 1;\nSELECT 'b';", None)));
        assert_ne!(
            lf,
            Checksum::of(&compiled("SELECT 1;\nSELECT 'a';", Some("drops data")))
        );
        assert!(lf.as_str().starts_with("sha256:v1:"));
    }
}
```

### 16.6 Decoding, drafts and the TOML loader

```rust
use migrater_schema::{Operation, Schema, SchemaError};
use serde::Deserialize;

use crate::{Error, FileMigration, MigrationMeta, Result, TransactionMode, Version};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    format: u32,
    version: u64,
    name: String,
    #[serde(default)]
    depends_on: Vec<String>,
    #[serde(default)]
    priority: i32,
    #[serde(default)]
    draft: bool,
    irreversible: Option<String>,
    #[serde(default)]
    up: Vec<Op>,
    #[serde(default)]
    down: Vec<Op>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Op {
    CreateTable {
        table: String,
        columns: Vec<ColumnDef>,
        #[serde(default)]
        timestamps: bool,
    },
    DropTable {
        table: String,
    },
    Sql {
        sql: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ColumnDef {
    name: String,
    #[serde(rename = "type")]
    ty: ColumnKind,
    len: Option<u32>,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    unique: bool,
    default: Option<bool>,
    references: Option<(String, String)>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum ColumnKind {
    Id,
    Integer,
    BigInteger,
    String,
    Text,
    Boolean,
    Timestamp,
}

/// Turns file bytes into text before anything is parsed or hashed. One
/// leading UTF-8 byte-order mark is removed; other encodings are refused,
/// never guessed.
pub fn decode_source(bytes: &[u8]) -> Result<&str> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if bytes.starts_with(b"\xFF\xFE") || bytes.starts_with(b"\xFE\xFF") {
        return Err(Error::Encoding(
            "UTF-16 is not supported; save the file as UTF-8".into(),
        ));
    }
    std::str::from_utf8(bytes)
        .map_err(|error| Error::Encoding(format!("invalid byte at offset {}", error.valid_up_to())))
}

/// Parses format 1. An unknown key is an error, so a typo cannot be ignored.
pub fn parse_toml(source: &str) -> Result<FileMigration> {
    let document: Document = toml::from_str(source)?;
    if document.format != 1 {
        return Err(Error::File(serde::de::Error::custom(format!(
            "unsupported migration format {}",
            document.format
        ))));
    }
    let build = |ops: Vec<Op>| {
        ops.into_iter()
            .map(Op::build)
            .collect::<Result<Vec<_>, _>>()
    };
    Ok(FileMigration {
        meta: MigrationMeta {
            version: Version::new(document.version)?,
            name: document.name,
            depends_on: document.depends_on,
            priority: document.priority,
            transaction: TransactionMode::default(),
            draft: document.draft,
            irreversible: document.irreversible,
        },
        up: build(document.up)?,
        down: build(document.down)?,
    })
}

impl Op {
    /// Goes through the public builder, so files and Rust obey one rule set.
    fn build(self) -> Result<Operation, SchemaError> {
        match self {
            Self::CreateTable {
                table,
                columns,
                timestamps,
            } => Schema::table(&table, |t| {
                for column in &columns {
                    let name = column.name.as_str();
                    let mut built = match column.ty {
                        ColumnKind::Id => t.big_integer(name).primary().auto_increment(),
                        ColumnKind::Integer => t.integer(name),
                        ColumnKind::BigInteger => t.big_integer(name),
                        ColumnKind::String => t.string_len(name, column.len.unwrap_or(255)),
                        ColumnKind::Text => t.text(name),
                        ColumnKind::Boolean => t.boolean(name),
                        ColumnKind::Timestamp => t.timestamp(name),
                    };
                    if column.required {
                        built = built.not_null();
                    }
                    if column.unique {
                        built = built.unique();
                    }
                    if let Some(value) = column.default {
                        built = built.default(value);
                    }
                    if let Some((table, column)) = &column.references {
                        built.references(table, column);
                    }
                }
                if timestamps {
                    t.timestamps();
                }
            }),
            Self::DropTable { table } => Ok(Operation::DropTable(
                migrater_schema::Identifier::new(&table)?,
            )),
            Self::Sql { sql } => Ok(Operation::RawSql(sql)),
        }
    }
}
```

### 16.7 Ordering, migration states and drift

```rust
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use migrater_schema::Operation;

use crate::migration::Compiled;
use crate::{Checksum, Error, Result, Snapshot, TransactionMode, Version};

#[derive(Debug, Clone)]
pub struct Step {
    pub version: Version,
    pub name: String,
    pub checksum: Checksum,
    pub transaction: TransactionMode,
    pub operations: Vec<Operation>,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub batch: i64,
    pub steps: Vec<Step>,
}

/// Kahn's algorithm. The heap makes ties deterministic: higher priority
/// first, then lower version, whatever order the files were discovered in.
pub(crate) fn order(migrations: Vec<Compiled>) -> Result<Vec<Compiled>> {
    let mut names = BTreeSet::new();
    let mut by_version: BTreeMap<Version, &str> = BTreeMap::new();
    for migration in &migrations {
        let meta = &migration.meta;
        if !names.insert(meta.name.as_str()) {
            return Err(Error::DuplicateName(meta.name.clone()));
        }
        if let Some(other) = by_version.insert(meta.version, &meta.name) {
            return Err(Error::DuplicateVersion(
                meta.version,
                other.to_owned(),
                meta.name.clone(),
            ));
        }
    }

    check_shape(&migrations)?;

    let mut waiting_on = vec![0_usize; migrations.len()];
    let mut dependents = vec![Vec::new(); migrations.len()];
    for (index, migration) in migrations.iter().enumerate() {
        for dependency in migration.meta.depends_on.iter().collect::<BTreeSet<_>>() {
            let source = find(&migrations, dependency).ok_or_else(|| Error::MissingDependency {
                migration: migration.meta.name.clone(),
                dependency: dependency.clone(),
            })?;
            waiting_on[index] += 1;
            dependents[source].push(index);
        }
    }

    let key = |i: usize| {
        (
            migrations[i].meta.priority,
            Reverse(migrations[i].meta.version),
            i,
        )
    };
    let mut ready: BinaryHeap<_> = (0..migrations.len())
        .filter(|&i| waiting_on[i] == 0)
        .map(key)
        .collect();
    let mut sorted = Vec::with_capacity(migrations.len());
    while let Some((_, _, index)) = ready.pop() {
        sorted.push(index);
        for &next in &dependents[index] {
            waiting_on[next] -= 1;
            if waiting_on[next] == 0 {
                ready.push(key(next));
            }
        }
    }
    if sorted.len() < migrations.len() {
        return Err(Error::Cycle(cycle_path(&migrations, &waiting_on)));
    }
    Ok(sorted
        .into_iter()
        .map(|index| migrations[index].clone())
        .collect())
}

/// A draft never runs. A finished migration has an up side, and a down side
/// unless it says why it has none.
fn check_shape(migrations: &[Compiled]) -> Result<()> {
    let drafts: Vec<String> = migrations
        .iter()
        .filter(|migration| migration.meta.draft)
        .map(|migration| migration.meta.name.clone())
        .collect();
    if !drafts.is_empty() {
        return Err(Error::Draft(drafts));
    }
    for migration in migrations {
        let name = || migration.meta.name.clone();
        if migration.up.is_empty() {
            return Err(Error::EmptyUp(name()));
        }
        match (&migration.meta.irreversible, migration.down.is_empty()) {
            (None, true) => return Err(Error::MissingDown(name())),
            (Some(_), false) => return Err(Error::DownOnIrreversible(name())),
            _ => {}
        }
    }
    Ok(())
}

/// A reference is a name or a 14 digit version. Names start with a letter,
/// so the two never overlap.
fn find(migrations: &[Compiled], reference: &str) -> Option<usize> {
    let version = reference.parse().ok();
    migrations.iter().position(|migration| {
        migration.meta.name == reference || Some(migration.meta.version.get()) == version
    })
}

/// Every unsorted node has an unsorted dependency, so this walk must repeat.
fn cycle_path(migrations: &[Compiled], waiting_on: &[usize]) -> Vec<String> {
    let mut path: Vec<usize> = waiting_on.iter().position(|&n| n > 0).into_iter().collect();
    while let Some(&current) = path.last() {
        let next = migrations[current]
            .meta
            .depends_on
            .iter()
            .filter_map(|reference| find(migrations, reference))
            .find(|&index| waiting_on[index] > 0);
        let Some(next) = next else { break };
        if let Some(start) = path.iter().position(|&index| index == next) {
            path.drain(..start);
            path.push(next);
            break;
        }
        path.push(next);
    }
    path.into_iter()
        .map(|index| migrations[index].meta.name.clone())
        .collect()
}

/// Compares the ordered registry with history and keeps what is pending.
pub(crate) fn pending(ordered: &[Compiled], snapshot: &Snapshot) -> Result<Plan> {
    let known: BTreeMap<Version, &Compiled> = ordered
        .iter()
        .map(|migration| (migration.meta.version, migration))
        .collect();
    for row in &snapshot.applied {
        let migration = known
            .get(&row.version)
            .ok_or_else(|| Error::MissingDefinition(row.name.clone()))?;
        if Checksum::of(migration) != row.checksum {
            return Err(Error::Edited(row.name.clone()));
        }
    }
    let applied: BTreeSet<Version> = snapshot.applied.iter().map(|row| row.version).collect();
    let steps = ordered
        .iter()
        .filter(|migration| !applied.contains(&migration.meta.version))
        .map(|migration| Step {
            version: migration.meta.version,
            name: migration.meta.name.clone(),
            checksum: Checksum::of(migration),
            transaction: migration.meta.transaction,
            operations: migration.up.clone(),
        })
        .collect();
    let batch = snapshot
        .applied
        .iter()
        .map(|row| row.batch)
        .max()
        .unwrap_or(0)
        + 1;
    Ok(Plan { batch, steps })
}
```

### 16.8 Version identity

```rust
use std::fmt;

use crate::{Error, Result};

/// A UTC timestamp, always 14 digits: `YYYYMMDDHHMMSS`.
/// A fixed width makes numeric, lexical and chronological order agree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(u64);

impl Version {
    pub const fn new(raw: u64) -> Result<Self> {
        if Self::is_valid(raw) {
            Ok(Self(raw))
        } else {
            Err(Error::InvalidVersion(raw))
        }
    }

    pub const fn is_valid(raw: u64) -> bool {
        let (year, month, day) = (
            raw / 10_000_000_000,
            raw / 100_000_000 % 100,
            raw / 1_000_000 % 100,
        );
        let (hour, minute, second) = (raw / 10_000 % 100, raw / 100 % 100, raw % 100);
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => 0,
        };
        year >= 1970
            && year <= 9999
            && day >= 1
            && day <= days
            && hour < 24
            && minute < 60
            && second < 60
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:014}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_real_14_digit_timestamps() {
        assert!(Version::is_valid(20_261_217_000_100));
        assert!(Version::is_valid(20_280_229_235_959));
        assert!(
            !Version::is_valid(202_612_170_001),
            "12 digits sort before every 14 digit version"
        );
        assert!(
            !Version::is_valid(20_260_229_000_000),
            "2026 is not a leap year"
        );
        assert!(!Version::is_valid(20_261_317_000_000));
        assert!(!Version::is_valid(20_261_217_240_000));
    }
}
```

### 16.9 SQLite driver, including the read strategy

```rust
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use migrater_core::{
    AppliedRow, Checksum, Driver, DriverError, ReadRefused, Session, Snapshot, Step, Tx, Version,
};
use migrater_schema::{Column, ColumnType, DefaultValue, Identifier, Operation, Table};
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, Row, Sqlite as Db, Transaction};

const HISTORY: &str = "CREATE TABLE IF NOT EXISTS _migrater_history (
    version INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    checksum TEXT NOT NULL,
    batch INTEGER NOT NULL,
    ordinal INTEGER NOT NULL UNIQUE,
    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
) STRICT";

pub struct Sqlite {
    path: PathBuf,
}

impl Sqlite {
    pub fn file(path: impl AsRef<Path>) -> Self {
        Self {
            path: path.as_ref().to_owned(),
        }
    }

    fn options(&self) -> SqliteConnectOptions {
        SqliteConnectOptions::new()
            .filename(&self.path)
            .busy_timeout(Duration::from_secs(10))
            .foreign_keys(true)
    }
}

impl Driver for Sqlite {
    type Session = SqliteSession;

    /// Reads history without creating or changing any file (rule D1).
    async fn read_snapshot(&self) -> Result<Snapshot, DriverError> {
        // A read changes nothing, so one retry is safe if a writer interferes.
        let mut attempts = 2;
        loop {
            let Some(mode) = read_mode(&self.path)? else {
                return Ok(Snapshot::default());
            };
            let before = stamp(&self.path)?;
            let options = self
                .options()
                .read_only(true)
                .immutable(mode == ReadMode::Immutable);
            let mut conn = options.connect().await?;
            let snapshot = history(&mut conn).await;
            conn.close().await?;
            let snapshot = snapshot?;
            // Immutable reads skip locking, so prove no writer started meanwhile.
            let undisturbed = mode == ReadMode::Shared
                || (stamp(&self.path)? == before && !sidecar(&self.path, "-wal").try_exists()?);
            if undisturbed {
                return Ok(snapshot);
            }
            attempts -= 1;
            if attempts == 0 {
                return Err(Box::new(ReadRefused(
                    "the database kept changing while it was read; try again when it is idle"
                        .into(),
                )));
            }
        }
    }

    async fn session(&self) -> Result<Self::Session, DriverError> {
        Ok(SqliteSession {
            conn: self.options().create_if_missing(true).connect().await?,
        })
    }
}

pub struct SqliteSession {
    conn: SqliteConnection,
}

impl Session for SqliteSession {
    type Tx<'s> = SqliteTx<'s>;

    async fn begin_locked(&mut self) -> Result<SqliteTx<'_>, DriverError> {
        // IMMEDIATE takes the write lock now. DEFERRED would let two runners
        // read the same history and fail only when the second one writes.
        Ok(SqliteTx {
            tx: self.conn.begin_with("BEGIN IMMEDIATE").await?,
        })
    }

    async fn close(self) -> Result<(), DriverError> {
        Ok(self.conn.close().await?)
    }
}

pub struct SqliteTx<'s> {
    tx: Transaction<'s, Db>,
}

impl Tx for SqliteTx<'_> {
    async fn snapshot(&mut self) -> Result<Snapshot, DriverError> {
        history(&mut self.tx).await
    }

    async fn execute(&mut self, operation: &Operation) -> Result<(), DriverError> {
        let sql = render(operation)?;
        // Safe to assert: names are validated `Identifier`s, text is escaped,
        // and raw SQL is written by the migration author, never by a user.
        sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    async fn record(&mut self, step: &Step, batch: i64) -> Result<(), DriverError> {
        sqlx::raw_sql(HISTORY).execute(&mut *self.tx).await?;
        sqlx::query(
            "INSERT INTO _migrater_history (version, name, checksum, batch, ordinal)
             SELECT ?, ?, ?, ?, COALESCE(MAX(ordinal), 0) + 1 FROM _migrater_history",
        )
        .bind(i64::try_from(step.version.get())?)
        .bind(&step.name)
        .bind(step.checksum.as_str())
        .bind(batch)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    async fn commit(self) -> Result<(), DriverError> {
        Ok(self.tx.commit().await?)
    }

    async fn rollback(self) -> Result<(), DriverError> {
        Ok(self.tx.rollback().await?)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadMode {
    /// Through SQLite's normal read path. Creates no file in this state.
    Shared,
    /// From the main file alone, without locks or sidecar files.
    Immutable,
}

/// Chooses a read that creates nothing, or refuses. `None` means there is
/// no database yet, so history is empty.
fn read_mode(path: &Path) -> Result<Option<ReadMode>, DriverError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut header = Vec::with_capacity(100);
    file.take(100).read_to_end(&mut header)?;
    if header.is_empty() {
        return Ok(None);
    }
    if header.len() < 100 || !header.starts_with(b"SQLite format 3\0") {
        return Err(format!("{} is not a SQLite database", path.display()).into());
    }
    let refuse = |why: &str| -> Result<Option<ReadMode>, DriverError> {
        Err(Box::new(ReadRefused(why.into())))
    };
    let wal = header[18] == 2;
    let exists = |suffix| sidecar(path, suffix).try_exists();
    match (wal, exists("-wal")?, exists("-shm")?, exists("-journal")?) {
        // Rollback-journal mode: a read-only open creates nothing. A journal
        // file means a writer is active or was interrupted; reading could
        // need to roll it back, which is a write.
        (false, _, _, true) => {
            refuse("a rollback journal is present; a writer is active or was interrupted")
        }
        (false, ..) => Ok(Some(ReadMode::Shared)),
        // WAL mode with both sidecars: SQLite reuses them and creates nothing.
        // Committed changes may still be in the -wal file, so read through it.
        (true, true, true, _) => Ok(Some(ReadMode::Shared)),
        // WAL mode with no sidecars: no connection is open and every change is
        // in the main file. A normal read would create both sidecars.
        (true, false, false, _) => Ok(Some(ReadMode::Immutable)),
        (true, ..) => refuse(
            "only one of the -wal and -shm files exists; open the database once with SQLite to repair it",
        ),
    }
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn stamp(path: &Path) -> io::Result<(u64, SystemTime)> {
    let meta = std::fs::metadata(path)?;
    Ok((meta.len(), meta.modified()?))
}

async fn history(conn: &mut SqliteConnection) -> Result<Snapshot, DriverError> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = '_migrater_history')",
    )
    .fetch_one(&mut *conn)
    .await?;
    if !exists {
        return Ok(Snapshot::default());
    }
    let rows = sqlx::query(
        "SELECT version, name, checksum, batch FROM _migrater_history ORDER BY ordinal",
    )
    .fetch_all(conn)
    .await?;
    let applied = rows
        .iter()
        .map(|row| {
            Ok(AppliedRow {
                version: Version::new(u64::try_from(row.try_get::<i64, _>("version")?)?)?,
                name: row.try_get("name")?,
                checksum: Checksum::from_stored(row.try_get("checksum")?),
                batch: row.try_get("batch")?,
            })
        })
        .collect::<Result<_, DriverError>>()?;
    Ok(Snapshot { applied })
}

fn render(operation: &Operation) -> Result<String, DriverError> {
    match operation {
        Operation::CreateTable(Table { name, columns }) => {
            let columns = columns.iter().map(column).collect::<Result<Vec<_>, _>>()?;
            Ok(format!(
                "CREATE TABLE {} (\n  {}\n)",
                quote(name),
                columns.join(",\n  ")
            ))
        }
        Operation::DropTable(name) => Ok(format!("DROP TABLE {}", quote(name))),
        Operation::RawSql(sql) => Ok(sql.clone()),
        // `Operation` is non-exhaustive, so a newer schema crate fails loudly.
        other => Err(format!("SQLite cannot run {other:?}").into()),
    }
}

fn column(column: &Column) -> Result<String, DriverError> {
    let name = quote(&column.name);
    if column.auto_increment {
        // Only the exact type INTEGER aliases the rowid. BIGINT is rejected here.
        return Ok(format!("{name} INTEGER PRIMARY KEY AUTOINCREMENT"));
    }
    let mut sql = match column.ty {
        ColumnType::Integer | ColumnType::BigInteger => format!("{name} INTEGER"),
        // SQLite ignores VARCHAR(n), so the bound becomes a real check.
        ColumnType::String(len) => format!("{name} TEXT CHECK (length({name}) <= {len})"),
        ColumnType::Text | ColumnType::Timestamp => format!("{name} TEXT"),
        ColumnType::Boolean => format!("{name} INTEGER CHECK ({name} IN (0, 1))"),
        ref other => return Err(format!("SQLite has no mapping for {other:?}").into()),
    };
    if column.primary {
        sql += " PRIMARY KEY";
    }
    if !column.nullable {
        sql += " NOT NULL";
    }
    if column.unique {
        sql += " UNIQUE";
    }
    match &column.default {
        None => {}
        Some(DefaultValue::Boolean(value)) => sql += &format!(" DEFAULT {}", u8::from(*value)),
        Some(DefaultValue::Integer(value)) => sql += &format!(" DEFAULT {value}"),
        Some(DefaultValue::Text(value)) => {
            sql += &format!(" DEFAULT '{}'", value.replace('\'', "''"))
        }
        Some(DefaultValue::CurrentTimestamp) => sql += " DEFAULT CURRENT_TIMESTAMP",
        Some(other) => return Err(format!("SQLite has no default for {other:?}").into()),
    }
    if let Some(key) = &column.references {
        sql += &format!(" REFERENCES {} ({})", quote(&key.table), quote(&key.column));
    }
    Ok(sql)
}

fn quote(name: &Identifier) -> String {
    format!("\"{name}\"")
}
```

### 16.10 Macro entry points and facade resolution

```rust
//! All procedural macros. Expansion only names paths in the `migrater` facade.
mod meta;
mod schema;

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

/// `#[derive(Migration)]` followed by `#[migration(version = ...)]`.
#[proc_macro_derive(Migration, attributes(migration))]
pub fn derive_migration(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    meta::from_derive(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// `#[migrater::migration(version = ...)]` on a type.
#[proc_macro_attribute]
pub fn migration(args: TokenStream, item: TokenStream) -> TokenStream {
    let args = parse_macro_input!(args as meta::Args);
    let item = parse_macro_input!(item as DeriveInput);
    meta::from_attribute(args, &item)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// `schema! { create users { ... } }`, a typed `Operation`.
#[proc_macro]
pub fn schema(input: TokenStream) -> TokenStream {
    let table = parse_macro_input!(input as schema::CreateTable);
    schema::expand(&table)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// The facade's path in the calling crate, even if the caller renamed it.
fn facade() -> syn::Result<proc_macro2::TokenStream> {
    use proc_macro_crate::{FoundCrate, crate_name};
    match crate_name("migrater") {
        // `extern crate self as migrater` in the facade makes this resolve.
        Ok(FoundCrate::Itself) => Ok(quote::quote!(::migrater)),
        Ok(FoundCrate::Name(name)) => {
            let name = syn::Ident::new(&name, proc_macro2::Span::call_site());
            Ok(quote::quote!(::#name))
        }
        Err(error) => Err(syn::Error::new(proc_macro2::Span::call_site(), error)),
    }
}
```

### 16.11 Shared metadata parser for the derive and the attribute

```rust
use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{DeriveInput, Error, Ident, LitBool, LitInt, LitStr, Result, Token, bracketed};

use crate::facade;

/// One parser for both macro forms, so they cannot drift apart.
#[derive(Default)]
pub struct Args {
    version: Option<LitInt>,
    name: Option<LitStr>,
    depends_on: Option<Vec<LitStr>>,
    priority: Option<LitInt>,
    transactional: Option<LitBool>,
    draft: Option<LitBool>,
    irreversible: Option<LitStr>,
}

impl Parse for Args {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut args = Self::default();
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            input.parse::<Token![=]>()?;
            match key.to_string().as_str() {
                "version" => set(&mut args.version, &key, input.parse()?)?,
                "name" => set(&mut args.name, &key, input.parse()?)?,
                "depends_on" => set(&mut args.depends_on, &key, names(input)?)?,
                "priority" => set(&mut args.priority, &key, input.parse()?)?,
                "transactional" => set(&mut args.transactional, &key, input.parse()?)?,
                "draft" => set(&mut args.draft, &key, input.parse()?)?,
                "irreversible" => set(&mut args.irreversible, &key, input.parse()?)?,
                _ => {
                    return Err(Error::new(
                        key.span(),
                        "unknown key; expected version, name, depends_on, priority, transactional, draft, irreversible or revision",
                    ));
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(args)
    }
}

fn set<T>(slot: &mut Option<T>, key: &Ident, value: T) -> Result<()> {
    match slot.replace(value) {
        None => Ok(()),
        Some(_) => Err(Error::new(key.span(), format!("`{key}` is set twice"))),
    }
}

/// `"users"` or `["users", "roles"]`.
fn names(input: ParseStream<'_>) -> Result<Vec<LitStr>> {
    if input.peek(LitStr) {
        return Ok(vec![input.parse()?]);
    }
    let list;
    bracketed!(list in input);
    Ok(Punctuated::<LitStr, Token![,]>::parse_terminated(&list)?
        .into_iter()
        .collect())
}

pub fn from_derive(item: &DeriveInput) -> Result<TokenStream> {
    let mut found = item
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("migration"));
    let Some(attr) = found.next() else {
        return Err(Error::new(
            item.ident.span(),
            "add #[migration(version = YYYYMMDDHHMMSS)] below the derive",
        ));
    };
    if let Some(second) = found.next() {
        return Err(Error::new_spanned(
            second,
            "only one #[migration(...)] is allowed",
        ));
    }
    expand(attr.parse_args()?, item)
}

pub fn from_attribute(args: Args, item: &DeriveInput) -> Result<TokenStream> {
    if let Some(attr) = item.attrs.iter().find(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "migration")
    }) {
        return Err(Error::new_spanned(
            attr,
            "use the derive or the attribute, not both",
        ));
    }
    let implementation = expand(args, item)?;
    Ok(quote!(#item #implementation))
}

fn expand(args: Args, item: &DeriveInput) -> Result<TokenStream> {
    let root = facade()?;
    let ident = &item.ident;
    let version = args
        .version
        .ok_or_else(|| Error::new(ident.span(), "`version` is required"))?;
    let raw: u64 = version.base10_parse()?;
    if !is_timestamp(raw) {
        return Err(Error::new(
            version.span(),
            "version must be a UTC timestamp of 14 digits, YYYYMMDDHHMMSS",
        ));
    }
    let name = args
        .name
        .map_or_else(|| snake_case(&ident.to_string()), |name| name.value());
    let depends_on = args.depends_on.unwrap_or_default();
    let priority = args
        .priority
        .map_or_else(|| quote!(0), |priority| quote!(#priority));
    let mode = match args.transactional.map(|flag| flag.value) {
        Some(true) => quote!(Required),
        Some(false) => quote!(Disabled),
        None => quote!(Preferred),
    };
    let draft = args.draft.is_some_and(|flag| flag.value);
    let irreversible = match args.irreversible {
        Some(reason) if reason.value().trim().is_empty() => {
            return Err(Error::new(
                reason.span(),
                "say why the migration cannot be reversed",
            ));
        }
        Some(reason) => quote!(::core::option::Option::Some(::std::string::String::from(#reason))),
        None => quote!(::core::option::Option::None),
    };
    let (impl_generics, type_generics, where_clause) = item.generics.split_for_impl();
    Ok(quote! {
        impl #impl_generics #root::Migration for #ident #type_generics #where_clause {
            fn meta(&self) -> #root::Result<#root::MigrationMeta> {
                ::core::result::Result::Ok(#root::MigrationMeta {
                    version: #root::Version::new(#raw)?,
                    name: ::std::string::String::from(#name),
                    depends_on: ::std::vec![#(::std::string::String::from(#depends_on)),*],
                    priority: #priority,
                    transaction: #root::TransactionMode::#mode,
                    draft: #draft,
                    irreversible: #irreversible,
                })
            }
        }
    })
}

/// A cheap shape check for a good span. `Version::new` stays the authority.
fn is_timestamp(raw: u64) -> bool {
    (19_700_101_000_000..=99_991_231_235_959).contains(&raw)
}

/// `CreateHTTPLogs` becomes `create_http_logs`.
fn snake_case(ident: &str) -> String {
    let chars: Vec<char> = ident.chars().collect();
    let mut out = String::with_capacity(ident.len() + 4);
    for (index, &current) in chars.iter().enumerate() {
        let after_lower = index > 0 && !chars[index - 1].is_uppercase();
        let before_lower = chars.get(index + 1).is_some_and(|next| next.is_lowercase());
        if current.is_uppercase()
            && index > 0
            && (after_lower || before_lower)
            && !out.ends_with('_')
        {
            out.push('_');
        }
        out.extend(current.to_lowercase());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::snake_case;

    #[test]
    fn names_follow_the_type() {
        assert_eq!(snake_case("CreateUsers"), "create_users");
        assert_eq!(snake_case("CreateHTTPLogs"), "create_http_logs");
        assert_eq!(snake_case("AddOAuth2Tokens"), "add_o_auth2_tokens");
    }
}
```

### 16.12 Facade, prelude and registration

```rust
//! The only crate an application depends on.
extern crate self as migrater;

pub use migrater_core::{
    Change, Driver, DynDriver, Error, FailureKind, FileMigration, Migration, MigrationMeta,
    Migrator, Plan, ReadRefused, Registry, Report, Result, Snapshot, TransactionMode, Version,
    decode_source, parse_toml,
};
pub use migrater_schema::{Operation, Schema, SchemaError, TableBuilder};

#[cfg(feature = "macros")]
pub use migrater_macros::{Migration, migration, schema};
#[cfg(feature = "sqlite")]
pub use migrater_sql::Sqlite;

pub mod prelude {
    // `migration` is left out on purpose: see rule MC-2.
    #[cfg(feature = "macros")]
    pub use crate::schema;
    pub use crate::{Change, Migration, Registry, Schema, register_migrations};
    /// `Result` inside a migration file: `()` or a `SchemaError`.
    pub use migrater_schema::Result;
}

/// Lists migrations at compile time. Declaration order does not matter,
/// because the planner sorts.
#[macro_export]
macro_rules! register_migrations {
    ($($migration:expr),* $(,)?) => {
        $crate::Registry::default()$(.with($migration))*
    };
}
```

### 16.13 The one command

```rust
//! Argument parsing for the one command, `cargo db`.
use std::ffi::OsString;

use clap::{Args, Parser, Subcommand};

#[derive(Debug, Parser, PartialEq, Eq)]
#[command(
    name = "cargo-db",
    bin_name = "cargo db",
    version,
    about = "Database migrations for any project"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum Command {
    /// Apply pending migrations as one batch.
    Migrate(Preview),
    /// Undo the latest batches.
    #[command(name = "migrate:rollback")]
    Rollback {
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
        steps: u32,
        #[arg(long)]
        confirm: bool,
        #[command(flatten)]
        preview: Preview,
    },
}

#[derive(Debug, Args, PartialEq, Eq)]
pub struct Preview {
    /// Show the plan without writing anything.
    #[arg(long)]
    pub dry_run: bool,
}

/// The word Cargo inserts: it runs `cargo db migrate` as `cargo-db db migrate`.
const SUBCOMMAND: &str = "db";

/// Only the one injected word is removed, so a direct `cargo-db migrate`
/// works too.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Cli, clap::Error> {
    let mut args: Vec<OsString> = args.into_iter().collect();
    if args.get(1).is_some_and(|arg| arg == SUBCOMMAND) {
        args.remove(1);
    }
    Cli::try_parse_from(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(args: &[&str]) -> Command {
        parse(args.iter().map(OsString::from)).unwrap().command
    }

    #[test]
    fn the_injected_word_is_removed_once() {
        let migrate = Command::Migrate(Preview { dry_run: false });
        assert_eq!(command(&["cargo-db", "db", "migrate"]), migrate);
        assert_eq!(command(&["cargo-db", "migrate"]), migrate);
        assert!(parse(["cargo-db", "db", "db", "migrate"].map(OsString::from)).is_err());
        assert!(
            parse(["cargo-db", "migrate:rollback", "--steps", "0"].map(OsString::from)).is_err()
        );
    }
}
```

```rust
use std::process::ExitCode;

fn main() -> ExitCode {
    match migrater_cli::parse(std::env::args_os()) {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => error.exit(),
    }
}
```

### 16.14 End-to-end lifecycle tests

```rust
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use migrater::FailureKind;
use migrater::prelude::*;
use migrater::{Driver, Error, Migrator, Operation, Sqlite, TransactionMode};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode};
use sqlx::{ConnectOptions, Connection, Row};

#[derive(Migration)]
#[migration(version = 20261217000100)]
pub struct CreateUsers;

impl Change for CreateUsers {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table("users", |table| {
            table.id();
            table.string("name").not_null();
            table.string("email").unique().not_null();
            table.string("password").not_null();
            table.boolean("active").default(true);
            table.timestamps();
        })
    }

    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table("users")
    }
}

#[migrater::migration(
    version = 20261217000200,
    depends_on = "create_users",
    transactional = true
)]
pub struct CreatePosts;

impl Change for CreatePosts {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table("posts", |table| {
            table.id();
            table.big_integer("user_id").references("users", "id");
        })
    }

    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table("posts")
    }
}

#[derive(Migration)]
#[migration(version = 20261217000300, name = "broken")]
struct Broken;
impl Change for Broken {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table("half_done", |t| t.id())?;
        schema.raw_sql("INSERT INTO nowhere VALUES (1)");
        Ok(())
    }
    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table("half_done")
    }
}

const USERS_TOML: &str = include_str!("users.toml");

fn users_operation() -> Operation {
    let mut schema = Schema::default();
    CreateUsers.up(&mut schema).unwrap();
    schema.into_operations().remove(0)
}

async fn run(driver: Sqlite, registry: Registry) -> migrater::Result<migrater::Report> {
    let snapshot = driver.read_snapshot().await.map_err(Error::Driver)?;
    Migrator::new(registry, driver, snapshot)
        .validate()?
        .plan()?
        .execute()
        .await
}

async fn tables(path: &std::path::Path) -> Vec<String> {
    let mut conn = SqliteConnectOptions::new()
        .filename(path)
        .connect()
        .await
        .unwrap();
    sqlx::query("SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .fetch_all(&mut conn).await.unwrap().iter().map(|r| r.get(0)).collect()
}

#[test]
fn builder_macro_and_toml_agree() {
    let from_macro = schema! {
        create users {
            id: BigInt [primary, auto_increment],
            name: String(255) [required],
            email: String(255) [unique, required],
            password: String(255) [required],
            active: Boolean [default(true)],
            timestamps
        }
    };
    assert_eq!(from_macro.unwrap(), users_operation());
    assert_eq!(
        migrater::parse_toml(USERS_TOML).unwrap().up,
        [users_operation()]
    );
}

#[test]
fn toml_typos_are_errors() {
    let typo = USERS_TOML.replace("unique = true", "uniqe = true");
    assert!(matches!(migrater::parse_toml(&typo), Err(Error::File(_))));
    let short = USERS_TOML.replace("20261217000100", "202612170001");
    assert!(matches!(
        migrater::parse_toml(&short),
        Err(Error::InvalidVersion(_))
    ));
}

#[test]
fn both_macro_forms_write_the_same_metadata() {
    let (users, posts) = (CreateUsers.meta().unwrap(), CreatePosts.meta().unwrap());
    assert_eq!(
        (users.name.as_str(), posts.name.as_str()),
        ("create_users", "create_posts")
    );
    assert_eq!(posts.depends_on, ["create_users"]);
    assert_eq!(posts.transaction, TransactionMode::Required);
}

#[tokio::test]
async fn applies_in_dependency_order_and_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    // Registered backwards on purpose.
    let first = run(
        Sqlite::file(&path),
        register_migrations![CreatePosts, CreateUsers],
    )
    .await
    .unwrap();
    assert_eq!(
        first.applied.iter().map(|v| v.get()).collect::<Vec<_>>(),
        [20261217000100, 20261217000200]
    );
    let second = run(
        Sqlite::file(&path),
        register_migrations![CreateUsers, CreatePosts],
    )
    .await
    .unwrap();
    assert_eq!((second.batch, second.applied.len()), (None, 0));
    assert_eq!(tables(&path).await, ["_migrater_history", "posts", "users"]);
}

#[tokio::test]
async fn preview_creates_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let driver = Sqlite::file(dir.path().join("app.db"));
    let snapshot = driver.read_snapshot().await.unwrap();
    let planned = Migrator::new(register_migrations![CreateUsers], driver, snapshot)
        .validate()
        .unwrap()
        .plan()
        .unwrap();
    assert_eq!(planned.preview().steps.len(), 1);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn failure_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    let error = run(
        Sqlite::file(&path),
        register_migrations![CreateUsers, Broken],
    )
    .await
    .unwrap_err();
    assert_eq!(error.to_string(), "`broken` failed at operation 2");
    assert!(tables(&path).await.is_empty());
}

#[tokio::test]
async fn competing_runners_apply_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    let mut planned = Vec::new();
    for _ in 0..2 {
        let driver = Sqlite::file(&path);
        let snapshot = driver.read_snapshot().await.unwrap();
        planned.push(
            Migrator::new(register_migrations![CreateUsers], driver, snapshot)
                .validate()
                .unwrap()
                .plan()
                .unwrap(),
        );
    }
    let (b, a) = (planned.pop().unwrap(), planned.pop().unwrap());
    let outcomes = tokio::join!(a.execute(), b.execute());
    let outcomes = [outcomes.0, outcomes.1];
    assert_eq!(outcomes.iter().filter(|o| o.is_ok()).count(), 1);
    let loser = outcomes.iter().find_map(|o| o.as_ref().err()).unwrap();
    assert!(matches!(loser, Error::StalePlan));
    assert_eq!(loser.kind(), FailureKind::Contention);
}

struct Node(u64, &'static str, &'static [&'static str], i32);
impl Change for Node {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table(self.1, |t| t.id())
    }
    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table(self.1)
    }
}
impl Migration for Node {
    fn meta(&self) -> migrater::Result<migrater::MigrationMeta> {
        Ok(migrater::MigrationMeta {
            version: migrater::Version::new(self.0)?,
            name: self.1.into(),
            depends_on: self.2.iter().map(|s| (*s).to_owned()).collect(),
            priority: self.3,
            transaction: TransactionMode::Preferred,
            draft: false,
            irreversible: None,
        })
    }
}

async fn planned(registry: Registry) -> migrater::Result<Vec<String>> {
    let plan = Migrator::new(registry, Sqlite::file("unused.db"), Default::default())
        .validate()?
        .plan()?;
    Ok(plan
        .preview()
        .steps
        .iter()
        .map(|s| s.name.clone())
        .collect())
}

#[tokio::test]
async fn planning_is_deterministic_and_explains_failures() {
    let order = planned(register_migrations![
        Node(20260101000004, "d", &["b", "20260101000003"], 0),
        Node(20260101000003, "c", &["a"], 5),
        Node(20260101000002, "b", &["a"], 0),
        Node(20260101000001, "a", &[], 0),
    ])
    .await
    .unwrap();
    assert_eq!(order, ["a", "c", "b", "d"]);

    let cycle = planned(register_migrations![
        Node(20260101000001, "a", &["c"], 0),
        Node(20260101000002, "b", &["a"], 0),
        Node(20260101000003, "c", &["b"], 0),
        Node(20260101000004, "tail", &["c"], 0),
    ])
    .await
    .unwrap_err();
    assert_eq!(cycle.to_string(), "dependency cycle: a -> c -> b -> a");

    let missing = planned(register_migrations![Node(
        20260101000001,
        "a",
        &["ghost"],
        0
    )])
    .await
    .unwrap_err();
    assert_eq!(
        missing.to_string(),
        "`a` depends on `ghost`, which is not registered"
    );
}

#[tokio::test]
async fn edits_to_applied_migrations_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    run(Sqlite::file(&path), register_migrations![CreateUsers])
        .await
        .unwrap();
    let mut edited = migrater::parse_toml(USERS_TOML).unwrap();
    edited.down = vec![Operation::RawSql("DROP TABLE IF EXISTS users".into())];
    assert!(matches!(
        run(Sqlite::file(&path), register_migrations![edited]).await,
        Err(Error::Edited(_))
    ));
    // The unedited file has the same checksum as the Rust version.
    let same = migrater::parse_toml(USERS_TOML).unwrap();
    assert!(
        run(Sqlite::file(&path), register_migrations![same])
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    assert!(matches!(
        run(Sqlite::file(&path), register_migrations![]).await,
        Err(Error::MissingDefinition(_))
    ));
}

#[test]
fn sqlite_rejects_unbounded_and_bad_columns() {
    let bad = Schema::table("t", |t| {
        t.string_len("a", 0);
    });
    assert!(bad.is_err());
    let dup = Schema::table("t", |t| {
        t.id();
        t.text("id");
    });
    assert_eq!(
        dup.unwrap_err().to_string(),
        "table `t` declares column `id` twice"
    );
    let inject = Schema::table("t\"; DROP TABLE x;--", |t| t.id());
    assert!(inject.is_err());
}

fn files(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

async fn wal_database(path: &std::path::Path) {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal);
    options.connect().await.unwrap().close().await.unwrap();
}

#[tokio::test]
async fn reads_create_no_files_in_any_journal_mode() {
    // Rollback-journal database.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    run(Sqlite::file(&path), register_migrations![CreateUsers])
        .await
        .unwrap();
    let before = files(dir.path());
    assert_eq!(
        Sqlite::file(&path)
            .read_snapshot()
            .await
            .unwrap()
            .applied
            .len(),
        1
    );
    assert_eq!(files(dir.path()), before);

    // WAL database with no connection open: no sidecars may appear.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    wal_database(&path).await;
    run(Sqlite::file(&path), register_migrations![CreateUsers])
        .await
        .unwrap();
    assert_eq!(files(dir.path()), ["app.db"]);
    assert_eq!(
        Sqlite::file(&path)
            .read_snapshot()
            .await
            .unwrap()
            .applied
            .len(),
        1
    );
    assert_eq!(files(dir.path()), ["app.db"]);
}

#[tokio::test]
async fn reads_see_changes_still_in_the_wal_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    wal_database(&path).await;
    run(Sqlite::file(&path), register_migrations![CreateUsers])
        .await
        .unwrap();
    // A second connection stays open, so the next commit stays in the -wal file.
    let mut open = SqliteConnectOptions::new()
        .filename(&path)
        .connect()
        .await
        .unwrap();
    sqlx::query("SELECT 1").execute(&mut open).await.unwrap();
    run(
        Sqlite::file(&path),
        register_migrations![CreateUsers, CreatePosts],
    )
    .await
    .unwrap();
    let before = files(dir.path());
    assert_eq!(before, ["app.db", "app.db-shm", "app.db-wal"]);
    let snapshot = Sqlite::file(&path).read_snapshot().await.unwrap();
    assert_eq!(
        snapshot.applied.len(),
        2,
        "an immutable read would miss the second row"
    );
    assert_eq!(files(dir.path()), before);
    open.close().await.unwrap();
}

#[tokio::test]
async fn unsafe_reads_are_refused_not_attempted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    wal_database(&path).await;
    std::fs::write(dir.path().join("app.db-wal"), b"").unwrap();
    let before = files(dir.path());
    let refused = Sqlite::file(&path).read_snapshot().await.unwrap_err();
    assert_eq!(Error::Driver(refused).kind(), FailureKind::ReadRefused);
    assert_eq!(files(dir.path()), before);
}

#[tokio::test]
async fn drafts_and_missing_down_sides_never_run() {
    let draft = migrater::parse_toml(
        "format = 1\nversion = 20261218000100\nname = \"add_phone\"\ndraft = true\nup = []\ndown = []\n",
    )
    .unwrap();
    let error = planned(register_migrations![draft]).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "draft migrations cannot run: add_phone; finish them and remove `draft = true`"
    );

    let no_down = USERS_TOML.replace("[[down]]\nop = \"drop_table\"\ntable = \"users\"\n", "");
    let error = planned(register_migrations![
        migrater::parse_toml(&no_down).unwrap()
    ])
    .await
    .unwrap_err();
    assert!(matches!(error, Error::MissingDown(_)));

    let irreversible = no_down.replace(
        "name = \"create_users\"",
        "name = \"create_users\"\nirreversible = \"drops data\"",
    );
    assert_eq!(
        planned(register_migrations![
            migrater::parse_toml(&irreversible).unwrap()
        ])
        .await
        .unwrap(),
        ["create_users"]
    );
}

#[tokio::test]
async fn byte_order_marks_and_crlf_do_not_change_identity() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    run(Sqlite::file(&path), register_migrations![CreateUsers])
        .await
        .unwrap();
    let mut windows = b"\xEF\xBB\xBF".to_vec();
    windows.extend(USERS_TOML.replace('\n', "\r\n").bytes());
    let same = migrater::parse_toml(migrater::decode_source(&windows).unwrap()).unwrap();
    let report = run(Sqlite::file(&path), register_migrations![same])
        .await
        .unwrap();
    assert!(
        report.applied.is_empty(),
        "the checksum must match the Rust definition"
    );
    let utf16 = migrater::decode_source(b"\xFF\xFEf\x00").unwrap_err();
    assert!(matches!(utf16, Error::Encoding(_)));
}
```

**Moving the slice into the full layout (item 01 onwards):**
- Split `driver.rs` into `driver/mod.rs`, `driver/dynamic.rs` and `driver/store.rs`. Add the `HistoryStore`, `JournalStore` and `SchemaInspector` traits on the session (§4.5).
- Move `version.rs` and `checksum.rs` under `id/`. Move `decode_source` to `source/decode.rs`. Move ordering into `plan/graph.rs`, state checks into `plan/graph.rs` and drift into `plan/drift.rs`.
- Move the SQLite read strategy into `sqlite/read.rs`. Replace the single `_migrater_history` table with the bookkeeping migrations from `contracts/history/sqlite`.
- Give `Migrator::new` a `RunContext`, and move `register_migrations!` and the prelude into their own files.
- Keep the tests passing at every move.

---

## 17. Decisions to record as ADRs on day one

| ADR | Decision | Reason |
|---|---|---|
| 0001 | MSRV 1.94.1, edition 2024, resolver 3 | Highest dependency MSRV (`mongodb` 3.11.0) |
| 0002 | Own locking, history and journal; SQLx for connections only | §2 item 4 |
| 0003 | Own exhaustive DDL renderer; no SeaQuery for DDL | §2 item 8; checksum independence (M10) |
| 0004 | Tokio is the only runtime | `mongodb` requires it; one runtime keeps features additive |
| 0005 | 14-digit UTC versions as `i64` | D19 |
| 0006 | Derive helper and attribute share the name `migration`; prelude omits the attribute | M2; keeps the API from the original research |
| 0007 | Unset environment counts as production | R8; safest default |
| 0008 | Rustls everywhere; `mysql-rsa` off | R5, R8 |
| 0009 | One command name, `cargo db`; no `cargo mg` | Product decision; one name to document, test and support |
| 0010 | SQLite read strategy by header and sidecars; refuse rather than create files | D1; reproduced behaviour of read-only and `immutable` opens |
| 0011 | Draft, reversible and irreversible states; generators write drafts | R1, §6.2 |
| 0012 | `--output` for output shape, `--format` for files written | C3 |
| 0013 | Configuration pipeline in core, not in the CLI | §12.1, rule C5 |

---

## 18. Sources

Checked 2026-12-18. "Tested" items were reproduced locally; the rest come from the linked page or crate source.

- Rust releases: https://blog.rust-lang.org/releases
- Rust 1.90 (`cargo publish --workspace`): https://blog.rust-lang.org/2025/09/18/Rust-1.90.0/
- Cargo external subcommands: https://doc.rust-lang.org/cargo/reference/external-tools.html#custom-subcommands
- Cargo features: https://doc.rust-lang.org/cargo/reference/features.html
- Procedural macros: https://doc.rust-lang.org/reference/procedural-macros.html
- `legacy_derive_helpers` tracking issue: https://github.com/rust-lang/rust/issues/79202
- Async fn in dyn trait goal: https://goals.rust-lang.org/2026/afidt-box.html
- SQLx changelog: https://github.com/launchbadge/sqlx/blob/main/CHANGELOG.md
- SQLx 0.9.1 migrator source: https://docs.rs/crate/sqlx-core/0.9.1/source/src/migrate/migrator.rs
- `SqlSafeStr` / `AssertSqlSafe`: https://docs.rs/sqlx/0.9.1/sqlx/trait.SqlSafeStr.html
- `sqlx-sqlite` libsqlite3-sys policy: https://docs.rs/sqlx-sqlite/0.9.1/sqlx_sqlite/
- RUSTSEC-2023-0071: https://rustsec.org/advisories/RUSTSEC-2023-0071
- SeaQuery SQLite table backend: https://docs.rs/sea-query/1.0.2/src/sea_query/backend/sqlite/table.rs.html
- MongoDB Rust driver 3.11.0: https://docs.rs/crate/mongodb/3.11.0
- nextest usage (no doctests): https://nexte.st/book/usage.html
- SQLite `ALTER TABLE` and the 12-step rebuild: https://www.sqlite.org/lang_altertable.html
- SQLite `PRAGMA foreign_keys`: https://www.sqlite.org/pragma.html#pragma_foreign_keys
- SQLite transactions: https://www.sqlite.org/lang_transaction.html
- PostgreSQL `CREATE INDEX` (concurrent builds, supported majors): https://www.postgresql.org/docs/current/sql-createindex.html
- PostgreSQL explicit locking: https://www.postgresql.org/docs/current/explicit-locking.html
- golang-migrate deadlock report: https://github.com/golang-migrate/migrate/issues/960
- PgBouncer features: https://www.pgbouncer.org/features.html
- MySQL atomic DDL: https://dev.mysql.com/doc/refman/8.4/en/atomic-ddl.html
- MySQL locking functions: https://dev.mysql.com/doc/refman/8.4/en/locking-functions.html
- MySQL implicit commit: https://dev.mysql.com/doc/refman/8.4/en/implicit-commit.html
- MongoDB transaction operations: https://www.mongodb.com/docs/manual/core/transactions-operations/
- MongoDB index builds: https://www.mongodb.com/docs/manual/core/index-creation/
- MongoDB `$expr`: https://www.mongodb.com/docs/manual/reference/operator/query/expr/
- MongoDB aggregation variables (`$$NOW`): https://www.mongodb.com/docs/manual/reference/aggregation-variables/
- SQLite write-ahead logging (read-only and sidecar files): https://www.sqlite.org/wal.html
- SQLite URI parameters (`mode=ro`, `immutable`): https://www.sqlite.org/uri.html
- SQLite file format (header byte 18, WAL mode): https://www.sqlite.org/fileformat2.html
- Laravel for Rust migrations: https://laravel.com/rust/docs/0.x/migrations.md
- SeaORM running migrations: https://www.sea-ql.org/SeaORM/docs/migration/running-migration/
- refinery README: https://docs.rs/crate/refinery/0.9.1/source/README.md
- crates.io trusted publishing: https://blog.rust-lang.org/2025/07/11/crates-io-development-update-2025-07