# Migrater implementation guide

**What this is:** the blueprint for building Migrater, a Rust schema-migration library with two interchangeable Cargo commands, `cargo db` and `cargo mg`. It covers the architecture, the full repository layout, the domain model, the per-database playbooks, the CLI, testing and release, and the ordered build checklist.
**Read with:** `docs/migrater-build-rules.md` (binding rules, cited here as R*, D*, M*, C*) and `docs/MIGRATER_MASTER_PROMPT.md` (how an agent works through this guide).
**Research date:** 2026-12-18. Every version and database behaviour below was checked in the registry, the manuals or a local experiment on that date. Re-check anything time-sensitive before using it (R5).

---

**Implementation status.** Read the [ledger](implementation/ledger.md) for evidence. Live database checks currently cover SQLite alone. The layout and code below describe the target design. The [contract suite](../contracts/README.md) records the executable subset. The earlier board plan is historical.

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
16. Historical reference excerpts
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
6. Dry runs that leave the target unchanged or refuse an unsafe read.
7. Declarative migrations usable from non-Rust projects.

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
| `migrater-core` | yes | Identity types, `Change`/`Migration`, registry, sources (TOML/SQL loaders), planner, typestate engine, driver traits, history and journal model, lock policy, guards, reports, secrets | Concrete drivers, `sqlx`, `mongodb`, `clap`, process exit |
| `migrater-macros` | yes (`proc-macro`) | `#[derive(Migration)]`, `#[migration]` attribute, `schema!` | Any runtime type; it emits facade paths |
| `migrater-sql` | yes | SQLite, PostgreSQL, MySQL drivers, renderers, introspection, locks, rebuilds | Planning logic |
| `migrater-nosql` | yes | MongoDB driver, lease, document renderer, introspection | SQL |
| `migrater` | yes | Facade, prelude, feature forwarding, `register_migrations!`, run-time backend selection, embedded API | Logic of its own beyond wiring |
| `migrater-cli` | yes | Parser, project resolution, generators, runner protocol, output, exit codes, `cargo-db` and `cargo-mg` | Database logic |
| `migrater-testkit` | no | Driver contract suite, fixtures, service handles, crash injection, filesystem diffing | Production code paths |
| `xtask` | no | Boundary, ledger, forbidden-marker and contract checks; release preflight | Anything shipped |

### 4.2 Dependency graph

Arrows read "depends on". The graph is acyclic and enforced by `xtask boundaries` (R3).

```
cargo db / cargo mg ──► migrater-cli ──► migrater ──┬──► migrater-sql ────┐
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

Drivers implement **generic** traits with associated types, so a borrowed transaction cannot outlive its session (M8). The engine stores a `Box<dyn DynDriver>` so a backend can be chosen at run time from a URL. Blanket implementations bridge the two; no driver writes boxed futures by hand. Historical examples are in §16.2.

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
│   ├── report.v1.schema.json         --output json output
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
│   │   │   ├── error.rs              Error enum with #[source] chains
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
│   │   │   │   ├── toml.rs           Format 1 loader (strict fields; shorthand and explicit forms)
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
│   │   │   │   ├── mod.rs            Driver, Session, Tx (generic, associated types)
│   │   │   │   ├── dynamic.rs        DynDriver, DynSession, DynTx + blanket impls (M8)
│   │   │   │   └── capability.rs     Capabilities per backend and per operation
│   │   │   ├── history.rs            Snapshot, AppliedRow, State
│   │   │   ├── journal.rs            JournalEntry, Phase (intent, outcome)
│   │   │   ├── inventory.rs          Managed objects for fresh
│   │   │   ├── lock.rs               LockPolicy (wait, poll interval), LockOutcome
│   │   │   ├── guard.rs              Environment, destructive-command guard (R8)
│   │   │   ├── seed.rs               Seeder, SeedMeta, RerunPolicy
│   │   │   ├── secret.rs             Secret, RedactedTarget
│   │   │   ├── target.rs             Target: backend kind, redacted display, project scope
│   │   │   └── report.rs             Report, StepReport (serde, schema-checked)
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
│   │   │   ├── backend.rs            connect(url) → Box<dyn DynDriver>; actionable error for a disabled feature
│   │   │   └── embed.rs              Embedded API taking the application's pool
│   │   └── tests/
│   │       ├── lifecycle.rs          End-to-end on SQLite (see §16)
│   │       ├── users.toml            Same users table as the Rust and macro forms
│   │       └── features.rs           Behaviour with each feature set
│   │
│   ├── migrater-cli/
│   │   ├── Cargo.toml                [[bin]] cargo-db, cargo-mg
│   │   ├── src/
│   │   │   ├── lib.rs                run(name, args) → ExitCode
│   │   │   ├── args.rs               clap definitions, injected-word stripping (C1)
│   │   │   ├── exit.rs               † from contracts/exit-codes.toml
│   │   │   ├── project/
│   │   │   │   ├── mod.rs            Project: root, config, paths
│   │   │   │   ├── discover.rs       --config, then parent walk; ambiguity errors
│   │   │   │   ├── config.rs         migrater.toml format 1 (deny_unknown_fields)
│   │   │   │   └── resolve.rs        Precedence: flags > MIGRATER_* env > file > defaults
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
│   │   │   ├── runner.rs             Native runner protocol v1 (argument arrays; no recursion)
│   │   │   ├── guard.rs              Prints target + affected objects; applies R8 guards
│   │   │   └── output/
│   │   │       ├── human.rs
│   │   │       └── json.rs           report.v1
│   │   ├── src/bin/
│   │   │   ├── cargo_db.rs           3 lines: run("db", args_os())
│   │   │   └── cargo_mg.rs           3 lines: run("mg", args_os())
│   │   └── tests/
│   │       ├── cli.rs                assert_cmd: both names, exit codes, stdout/stderr split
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
│           ├── forbid.rs             Banned markers (R1)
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

The [live ledger](implementation/ledger.md) has one row per crate and one per numbered item. Record scope, status, R11 evidence with the implementation commit, and test names. `cargo xtask ledger` checks row coverage, crate presence and completion evidence. See [ADR 0009](adr/0009-contract-bootstrap.md) for the bootstrap order.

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
    ├── main.rs                       migrater::runner::main(registry::all())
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
| `Checksum` | `sha256:v1:<64 hex>` over canonical bytes | Self-describing; can evolve (M10) |
| `Revision` | Free string, required for native migrations that run opaque code (`Operation::Custom`) | Their behaviour cannot be hashed; the author bumps the revision when it changes |
| `RunId` | Time-ordered unique id | Ties journal rows to one run |

### 6.2 Migrations

- `Change` gives the `up` and `down` operation lists. The schema-level `Result` defaults to `()`, so both `-> Result` and the earlier plan's `-> Result<()>` compile.
- `Migration` gives `MigrationMeta`: version, name, `depends_on` (names or versions), `priority` (tie-break only, not hashed), `transaction` (`Required`, `Preferred`, `Disabled`) and `reversible` (`Yes` or `No { reason }`).
- An empty up/down pair without an irreversible reason is a draft. Check its name and version, warn, and exclude it from the plan, checksums and history. Reject dependencies on drafts. With nonempty up, require either nonempty down or a nonblank irreversible reason, never both. Reject down-only definitions.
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

`Migrator<Unvalidated>::new(config, registry, driver, snapshot)` → `.validate()?` → `Migrator<Validated>` → `.plan()?` → `Migrator<Planned>` → `.preview()` (read-only) or `.execute().await?`, which consumes it. Rollback uses `.plan_rollback(steps)?`, which returns `Migrator<Planned>` with an inverse plan. Historical examples are in §16.3.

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

The executable SQLite definitions are the [up migration](../contracts/history/sqlite/0001_bookkeeping.up.sql) and [down migration](../contracts/history/sqlite/0001_bookkeeping.down.sql). Test both directions on SQLite (R6). The schema version is database-wide. Inventory ownership is unique per physical object. Never put bound values or credentials in journal details (R8).

**Writing rules**
- **Transactional step:** journal `intent`, the operations, the history row and journal `outcome` all in the run's one transaction.
- **Non-transactional step (D9):** commit `intent`, run **one** statement, commit `outcome` (and the history row when the migration's last step completes). A crash between the two leaves `intent` alone, which planning reports as *interrupted*.

---

## 8. Execution lifecycle

```
plan ─► open dedicated session ─► acquire lock (poll ≤ lock_wait) ─► reread snapshot ═ plan's? ──no──► StalePlan (exit 3)
                                                                          │ yes
                                     ┌────────────────────────────────────┘
                                     ▼
          for each step, by its mode after capability negotiation:
          ├─ transactional ─► BEGIN ─► ops ─► history + journal ─► COMMIT (retry COMMIT on busy, never rerun)
          └─ journaled     ─► intent ─► one statement ─► outcome ─► next statement …
                                     ▼
                         release lock ─► close session ─► report
```

**Capability negotiation** happens before the first write. For each step the driver answers, per operation, whether it can run inside a transaction. A step marked `Required` that contains an operation needing to run outside one is refused with zero writes. `Preferred` falls back to journaled execution. `Disabled` always journals.

**SQLite batching.** All-transactional batches share one `BEGIN IMMEDIATE` through history and commit. Keep control of the same transaction across a busy commit. A commit API that consumes the handle and schedules a rollback on error cannot implement D4 on its own. Journal operations such as `VACUUM` individually under a lease. Reject mixed plans requiring atomicity before writing. Never claim atomicity across journal boundaries.

**PostgreSQL batching:** one transaction per migration, so a failure stops the batch with earlier migrations kept, and the report says which. Steps containing concurrent index operations are journaled per statement.

**Failure handling**

| Situation | What Migrater does | Exit |
|---|---|---|
| Transactional step fails | Awaits rollback explicitly, reports migration and operation index | 1 |
| Journaled statement fails cleanly | Writes `outcome = failed`, stops | 1 |
| Crash or connection loss mid-statement | Leaves `intent`; next run refuses until `recover` | 5 |
| Lock not acquired within `lock_wait` | Writes nothing | 4 |
| Snapshot changed under the lock | Writes nothing | 3 |
| Cancelled (Ctrl-C) | Stops at the next safe point, then rolls back or writes `outcome = ambiguous` | 1 or 5 |

**`recover`** reads the journal, inspects the actual schema, and offers exactly one of: `--resume` (the step's remaining statements, when the observed schema shows the interrupted statement either fully applied or not at all), `--mark-applied` or `--mark-rolled-back` (records the observed state after showing a diff and asking for `--confirm`). Each action writes a `recover` journal row naming the operator's choice.

---

## 9. Backend playbooks

### 9.1 SQLite (step 13)

- Return an empty snapshot without opening an absent file. Enforce D1 before opening a target. A WAL header (offsets 18 or 19 equal 2), sidecars or an uncertain snapshot require refusal unless a consistent, side-effect-free read is guaranteed. Read-only connection flags alone provide no such guarantee. For a live database require a read-only VFS or equivalent isolation against races. Never assume immutability. Test both refusal and a quiescent snapshot.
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
- Lease (D15): `findOneAndUpdate({_id: project, $expr: {$lt: ["$expires_at", "$$NOW"]}}, …)` with an aggregation-pipeline update setting `owner`, incrementing `token` on takeover, and `expires_at = $$NOW + ttl`, with `w: "majority"`. Create the initial record with a unique project key. Treat a duplicate insert as contention. Renew at a third of the TTL only when owner and token match and the lease is unexpired. A stale holder must never renew or release a successor’s lease. On failure, stop before the next step. Verify these races on real servers before enabling MongoDB.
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

Keys for both metadata forms: `version` (required, 14 digits), `name` (default: the type name in snake case, `CreateHTTPLogs` → `create_http_logs`), `depends_on` (`"x"` or `["x", "y"]`), `priority`, `transactional` (`true` → `Required`, `false` → `Disabled`, absent → `Preferred`), `irreversible = "reason"`, `revision = "…"`.

### 10.2 Acceptance example for the public API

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

Historical diagnostic expectations for Rust 1.97. Recheck with the installed compiler.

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

### 10.4 Native runner protocol (step 23)

- `init --format rust` generates `database/runner/` (§5.2). `migrater.toml` gets `[runner] command = ["cargo", "run", "--quiet", "--manifest-path", "database/runner/Cargo.toml", "--"]` or a prebuilt binary path.
- The launcher rejects any inherited depth, even an empty string. The protocol child accepts exactly depth 1 and protocol 1. A child cannot relaunch. The CLI starts the runner with an argument array, environment `MIGRATER_RUNNER_PROTOCOL=1` and `MIGRATER_RUNNER_DEPTH=1`, passes the resolved target **by reference** (the env var name, never the URL), and reads newline-delimited JSON frames (`hello`, `plan`, `step`, `report`, `error`) defined in `contracts/runner-protocol.v1.md`.
- A runner reporting a different protocol number is refused with an upgrade message.
- The registry file is maintained between `// migrater:registry:start` and `// migrater:registry:end` markers with `toml_edit`-style surgical edits. Hand-written code outside the markers is preserved, which a test checks byte for byte.

---

## 11. Command-line interface

### 11.1 Commands

Each command appears in `--help` only once it works end to end (R4, C2).

| Command | Writes? | Guards | Behaviour |
|---|---|---|---|
| `init [--backend B] [--format toml\|sql\|rust]` | files | exclusive create | Writes `migrater.toml` and directories. Refuses to overwrite. |
| `make:migration <name>` | files | exclusive create | Unique UTC version (bumps a second on collision), template in the project's format |
| `make:seeder <name>` | files | exclusive create | Seeder template |
| `migrate:validate [--offline]` | no | — | Registry, graph, capabilities; with a connection, history drift too |
| `migrate:status` | no | — | Pending, applied (batch, time), edited, missing, interrupted, out of order |
| `migrate [--dry-run] [--seed] [--allow-out-of-order]` | yes | lock | Applies pending migrations as one batch; second run writes nothing |
| `migrate:rollback [--steps N] [--dry-run] --confirm` | yes | R8 | Undo the last N batches (default 1) |
| `migrate:refresh [--seed] [--dry-run] --confirm` | yes | R8 | All downs in reverse recorded order, then all ups |
| `migrate:fresh [--seed] [--dry-run] --confirm` | yes | R8, D17 | Inventory-driven drop, history reset, replay |
| `recover` | no | D1 | Inspect interrupted steps and show the recovery choices (§8) |
| `recover (--resume\|--mark-applied\|--mark-rolled-back) --confirm` | yes | R8 | Resolve an interrupted step after inspection (§8) |
| `baseline --version V --confirm` | yes | R8 | Records verified existing objects as applied up to V |
| `schema:inspect` | no | — | Actual tables, columns, indexes and constraints (or collections and indexes) |
| `debug-migrations` | no | — | Discovery, ordering, capabilities and history, all redacted |
| `seed [name] [--rerun] [--dry-run]` | yes | lock | Registered seeders in dependency order |

Global flags: `--config PATH`, `--connection NAME`, `--path DIR`, `--output human|json`, `--verbose`, `--lock-wait DURATION`, `--no-color`.

### 11.2 Exit codes (`contracts/exit-codes.toml`)

| Code | Name | Meaning |
|---|---|---|
| 0 | `ok` | Done (including "nothing to do") |
| 1 | `execution_failed` | A step failed and was rolled back or recorded as failed |
| 2 | `usage` | Bad arguments (clap's own code) |
| 3 | `refused_plan` | Validation or drift: edited, missing, cycle, stale plan, out of order |
| 4 | `contention` | Lock or lease not acquired within `lock_wait` |
| 5 | `recovery_required` | An interrupted or ambiguous step must be resolved with `recover` |
| 6 | `refused_guard` | Destructive command without `--confirm`, or a forbidden environment |
| 7 | `configuration` | Missing, ambiguous or invalid configuration; backend feature not compiled in |

### 11.3 Cargo dispatch

Cargo runs `cargo db migrate` as `cargo-db db migrate` (checked on Cargo 1.97). The parser removes exactly one leading `db` or `mg`, so `cargo-db migrate` also works and `cargo-db db db migrate` is rejected. Required outcomes at item 03 include success 0, unknown subcommand 2, `--steps 0` rejected by the parser.

---

## 12. Configuration and file formats

### 12.1 `migrater.toml` (format 1)

```toml
format = 1
project = "shop"                       # scopes bookkeeping rows
default_connection = "local"
migrations = "database/migrations"     # relative to this file
seeders = "database/seeders"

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
- Resolve the chosen config path first. Anchor all project paths to its parent, including overrides. Merge each setting once, validate the selected named connection and freeze an immutable `ResolvedConfig` shared through `Arc`. A lower-precedence source cannot overwrite a higher one. The environment defaults to production. No implicit dotenv or YAML loading.
- Generate and discover in that one directory. Use `YYYYMMDDHHMMSS_name.toml` or a matching SQL pair. Verify filename identity against content. Derive shorthand names from the filename. Reject ambiguous names, duplicate versions and invalid UTC dates. Reserve files exclusively and advance collisions by one real second.
- `init --format rust --output json` selects Rust authoring and JSON reporting independently. Both command names share one parser. The CLI resolves the project and formats the result. Core validates, plans, applies policy, executes and reports on every path.

### 12.2 TOML migration file (format 1)

Use the explicit form in `20261217000100_create_users.toml`.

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

Other keys: `depends_on`, `priority`, `transaction = "required" | "preferred" | "disabled"`, `irreversible = "reason"`, `backends = ["postgres"]`.

### 12.3 SQL pairs

`20261217000300_add_phone.up.sql` with `20261217000300_add_phone.down.sql`. Optional header directives in the first comment lines:

```sql
-- migrater: depends_on = ["create_users"]
-- migrater: transaction = "disabled"
-- migrater: backends = ["postgres"]
-- migrater: owns = ["index:users_phone_idx"]
```

An orphan `.up.sql` without `.down.sql` requires `-- migrater: irreversible = "reason"`. A duplicate version across TOML, SQL and native sources is an error at discovery. SQL bodies, including dollar-quoted PostgreSQL function bodies, are passed through unchanged; decode UTF-8 and strip one initial BOM before parsing. Normalize only CRLF to LF for checksums. Keep interior BOMs, whitespace and lone CR.

---

### 12.4 Execution boundaries

`RunContext` carries immutable `ResolvedConfig`, `ExecutionPolicy`, `RunMetadata` and a `RedactedTarget`. Expose inspection through the facade. `SchemaInspector`, `HistoryStore` and `JournalStore` borrow the same locked execution session. They cannot acquire independent pool connections. `CapabilitySet` describes operation support before any write. `MigrationObserver` consumes progress events. It cannot replay or commit a step. `ExecutionReport` describes persisted effects.

Use a typed `FailureKind` for validation, contention, transaction abort, connection loss, ambiguous outcome and recovery required. A negative lookup and an error are distinct. Never translate a missing executor or failed query into a successful uniqueness check. Keep form validation, ORM, HTTP middleware, application containers and general-purpose configuration outside Migrater. Database constraints enforce uniqueness under races.

Retry only bounded lock acquisition, safe reads and a busy SQLite commit on its original transaction. Never replay successful work or an uncertain statement. Roll back known transactional failures explicitly. A lost acknowledgement or an unresolved intent blocks writes pending inspection and recovery. See [ADR 0010](adr/0010-execution-safety.md).

## 13. Testing strategy

| Layer | Tool | What it proves |
|---|---|---|
| Unit | `cargo nextest` | Identity rules, builders, encoder, parser edge cases |
| Property | `proptest` | Ordering is a valid topological order and stable under shuffling; checksum changes when any hashed field changes and only then |
| Contract suite | `migrater-testkit::contract` | Every driver passes D1–D18 against a real server |
| Compile-pass / compile-fail | `trybuild` | Macro output and diagnostics; typestate misuse (§10.3) |
| Doctests | `cargo test --doc` | Every public example compiles (nextest skips these) |
| CLI | `assert_cmd`, `trycmd`, `insta` | Both names, exit codes, stdout/stderr split, JSON schema, redaction |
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

### 13.2 Investigation regressions tied to the checklist

Run `cargo xtask contracts` from the workspace. The [case map](../contracts/README.md) links the Java observations, disposable SQLite experiments and permanent Rust tests to the owning increments. Keep the assertions as the production code replaces the reference harness. The tests belong to 01, and each owning item requires production evidence before completion.

### 13.3 Extra acceptance tests from the research

- CRLF, LF and BOM copies of a SQL file hash equally; a changed string literal does not.
- A failed run frees the lock immediately, even with a pool still open.
- A cancelled waiter holds no lock afterwards.
- A rollback that reaches an irreversible migration refuses before any change.
- An edited down part makes rollback refuse.
- A late-merged lower version is labelled and refused, and applied with `--allow-out-of-order`.
- `fresh` with the environment unset and no `--confirm` refuses (exit 6).
- A SQLite rebuild of a parent table keeps `ON DELETE CASCADE` children (D5 regression).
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
- Afterwards, `xtask release verify` installs `migrater-cli` from crates.io into a clean root and runs the developer contract (step 32) with both command names.

---

## 15. Ordered build checklist (01–32)

Work top to bottom. An item is `done` only when its code, tests, user docs and gate evidence are in the ledger (R2). Each item names its **Done when** evidence. A ✦ marks historical examples in §16, never completion. Items 01 and 02 share the contract harness and minimal workspace bootstrap per ADR 0009. Keep the following 32 increments in order.


**01. Capture existing behaviour as fixtures.** Read the Forge Java command factory, generator, migration contract, history and discovery utilities, dependency resolver and sample migrations. Write `fixtures/java-forge/` (users, forms, posts) with expected schema, dependencies, batches and reverse order, and `fixtures/regressions/` for the seven cases and investigation failures (§13.1–13.2). Fix the Java issues in the translation: one migrations directory, `--steps N` meaning N batches, no MySQL-only statements in `fresh`, one connection for execution and history.
*Done when:* real fixtures load in Rust, contain no credentials, live paths or Java runtime dependency, and the contract tests pass. Bootstrap only the harness and its checks alongside 01. Verify the full workspace gate at 02. The [regression map](../contracts/README.md#permanent-regression-map) is part of each listed item’s acceptance criteria.

**02. ✦ Bootstrap the workspace.** Reserve all nine identities in the ledger. Create the two support members and register each product member with its first working increment (R1, R4). Add `[workspace.dependencies]`, `[workspace.lints]` (§16.1), `rust-toolchain.toml`, `rustfmt.toml`, `clippy.toml`, `deny.toml`, `.gitattributes`, the ledger, ADRs 0001–0008 (§17), `xtask` with `forbid`, `boundaries` and `ledger`, and the CI workflows.
*Done when:* a clean checkout passes the R11 gate; `cargo metadata` shows only the §R3 edges.

**03. ✦ Prove both Cargo entry points.** One parser, two three-line binaries, injected-word stripping (C1).
*Done when:* `tests/install.rs` installs into a temporary root and, from a directory without `Cargo.toml`, checks help, version, an unknown command (exit 2), colon syntax and identical output under both names.

**04. Resolve a project consistently.** §12.1: discovery, precedence, relative-path anchoring, named connections, environment overrides, unknown-key rejection, `Secret` and `RedactedTarget`.
*Done when:* tests cover nested directories, missing config (exit 7), two candidates, spaces in paths, and a planted password absent from every output.

**05. Offline initialisation and generation.** `init` and `make:migration` for TOML (default `database/migrations/`), unique UTC versions with collision bump, exclusive creation, name validation, path-traversal rejection.
*Done when:* two migrations generated in the same second both exist, load once each, and validate.


**06. ✦ Public domain model.** `Version`, `Name`, `Batch`, `Checksum`, `Revision`, `RunId`; `Change` and `Migration`; `MigrationMeta` with `reversible`; typed errors with source chains.
*Done when:* tests cover invalid values, bounds, leap days, duplicate ids and names.

**07. ✦ Schema builder.** Full `Operation` set for tables, columns, indexes and constraints (§6.3); `varchar::<N>` with a const check, plus `string_len` checked at run time; incompatible-modifier rules in `validate.rs`.
*Done when:* const and dynamic forms produce identical operations; every incompatible pair is rejected; compile-fail for `varchar::<0>`.

**08. ✦ Standalone definitions.** TOML format 1 (explicit and shorthand), SQL pairs with header directives, irreversible markers, backend restrictions, discovery across formats.
*Done when:* the users fixture from TOML equals the builder's operations; orphans, cross-format duplicates and unknown keys are rejected; dollar-quoted SQL is preserved.

**09. ✦ Reproducible identity.** Canonical encoding (§16.4) of metadata, dependencies, transaction mode, reversibility, revision, and both directions; `down_checksum` stored separately. Strip one leading UTF-8 BOM in the decoder before CRLF normalisation (M10).
*Done when:* property tests show every hashed field changes the checksum; the same input gives the same checksum on Linux, macOS and Windows CI; priority does not change it.

**10. ✦ Deterministic planning.** §6.4 in full, including out-of-order policy, interrupted detection and the rollback dependents check.
*Done when:* shuffled discovery gives one order; cycle paths print; multi-batch reversal uses recorded `ordinal` order.

**11. ✦ Typestate.** §6.5 with private state fields and `plan_rollback`.
*Done when:* trybuild rejects premature execution, a forged `Planned` and a reused plan.

**12. ✦ Asynchronous driver boundary.** Generic traits with `Tx<'s>` borrowing the session, boxed-future mirrors with blanket impls (§16.2), capability model.
*Done when:* one contract test runs through both generic and dynamic dispatch; a compile-fail test shows a transaction cannot outlive its session; cancellation and timeout tests leave no lock.


**13. ✦ SQLite and bookkeeping.** Bookkeeping internal migrations from `contracts/history/sqlite`, renderer (D6, `CHECK` for strings and booleans), inspection, rebuild path (D5), lock lease for non-transactional steps.
*Done when:* reads against an empty directory create nothing (fsdiff); history survives reopening; the D1 WAL refusal and D5 cascade regressions pass.

**14. Read-only CLI workflows.** `migrate:validate`, `migrate:status`, `schema:inspect`, `debug-migrations` and `--dry-run` previews on the real loader and SQLite driver; all drift reported in one run.
*Done when:* missing database, read-only file, edited file, absent tables and interrupted history each give the documented output, with no change on disk.

**15. ✦ Atomic apply.** `migrate` per §8 on SQLite.
*Done when:* two competing processes apply once; a failing second statement leaves nothing; a cancel mid-run leaves nothing; a rerun writes nothing.

**16. Rollback and refresh.** §6.4 step 5 and §8, with the journal as audit trail.
*Done when:* three batches with `--steps 2`; excessive counts refused; irreversible and edited-down refusals; foreign keys respected; failure halfway through a down leaves the prior state.

**17. Guarded fresh.** Inventory from created objects and `owns` declarations; guards (R8, D17).
*Done when:* a failed transactional fresh restores data; unmanaged objects and unset environment refuse; every guard tested through both binaries.

**18. Recoverable non-transactional execution.** Capability negotiation, `Required`/`Preferred`/`Disabled`, journaled steps (D9), `recover`.
*Done when:* injected crashes before and after DDL and before and after journal writes are detected and reconciled; blind retries are blocked.


**19. PostgreSQL.** §9.2 in full; contract suite on 15–19.
*Done when:* contention, connection loss, multiple schemas, the D8 concurrent-index regression and recovery pass on a real server.

**20. MySQL.** §9.3 in full.
*Done when:* a failing second DDL statement, an interrupted fresh, lock loss and reconciliation pass on 8.4 and 9.x, and the report states exactly what persisted.

**21. Document operations and MongoDB.** Document `Operation`s, TOML and Rust builders for them, §9.4 in full.
*Done when:* replica set and standalone pass; stale leases, concurrent runners, transaction restrictions and refusal of SQL-only operations are tested.

**22. Feature isolation.** Additive `sqlite`, `postgres`, `mysql`, `mongodb` and `macros` features forwarded through the facade and the CLI; a driver-free library build; the default CLI install includes all four drivers.
*Done when:* `cargo hack` passes; dependency trees are inspected per feature; a disabled backend yields exit 7 with the feature to enable.


**23. Native migrations without macros.** Hand-written `impl Change` and `impl Migration`, the embedded API, `init --format rust`, Rust `make:migration`, the runner protocol (§10.4).
*Done when:* a renamed dependency, an application workspace, a prebuilt runner and a no-compiler standalone run all pass; recursion is refused.

**24. ✦ Derive.** §10.1 with default naming, spans and renamed-crate support.
**25. ✦ Attribute macro.** Same parser (M3), preserves the item, rejects double declaration.
**26. ✦ Schema macro.** Every column type and modifier; equivalence with builder and TOML; compile-fail with spans.
**27. ✦ Declarative registration.** `register_migrations!` with `$crate`, trailing commas, empty registry, plus the generator-maintained registry file.
*Done when (24–27):* §10.3 table fully pinned with trybuild; equivalence tests pass; a mixed native/TOML/SQL project plans correctly.

**28. Seeders.** Rust, TOML, SQL and document seeders; dependencies; rerun policy; previews; `--seed`; separate seed history.
*Done when:* duplicate prevention, deliberate reruns, missing prerequisites and a seed failure after migrations commit are reported clearly.


**29. Reporting and failure handling.** Structured `Report`; human and JSON output (report.v1); verbose diagnostics; durations, lock waits, partial progress; stable exit codes.
*Done when:* stdout/stderr separation, redaction, broken connections and cancellation tests pass, and output is identical under both names.

**30. Adoption.** `examples/standalone`, `native-runner`, `axum-app` and `actix-app`; the Java translation guide; `baseline`.
*Done when:* baseline records only verified objects, preserves rows, and refuses mismatches and ambiguous legacy history.

**31. Compatibility suite.** Everything in §13 on MSRV and stable, three operating systems, all service versions, with supported versions recorded in `docs/user/backends/*.md`.
*Done when:* CI is green across the matrix and no required suite can skip silently.

**32. Package and release.** Names, licences, docs, changelog, format compatibility notes; dry-run publish against an isolated registry; first manual release of each crate, then trusted publishing.
*Done when:* a clean machine runs `cargo install migrater-cli` and the developer contract below passes with both names.

### Developer contract (the end-to-end acceptance script)

```sh
cargo db init --backend sqlite --format toml
cargo mg make:migration create_users_table
# Fill the generated draft using the users fixture before applying.
cargo db migrate:validate
cargo mg migrate --dry-run
cargo db migrate
cargo mg migrate:status
cargo db schema:inspect
cargo mg make:seeder demo_users
# Add seed data. Confirm the target is disposable and allows destructive work.
cargo db seed
cargo mg migrate:rollback --steps 1 --confirm
cargo db migrate
cargo mg migrate:refresh --confirm
cargo db migrate:fresh --confirm
```

---

## 16. Historical reference excerpts

The previously cited `migrater-reference-slice.tar.gz` is absent. Its reported 13 passing tests cannot be reproduced from the excerpts or used as gate evidence. The ✦ marks identify historical examples. They cover only SQLite and a small operation set. In particular the read-only connection excerpt lacks the WAL guard required by D1, and argument parsing alone cannot prove Cargo dispatch. Use the contracts and ledger for current behaviour.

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

### 16.3 Typestate engine

```rust
use crate::driver::DynTx;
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
        let mut tx = session.begin_locked().await.map_err(Error::Driver)?;
        match apply(tx.as_mut(), &plan, &self.snapshot).await {
            Ok(()) => {
                tx.commit().await.map_err(Error::Driver)?;
                let applied = plan.steps.iter().map(|step| step.version).collect();
                Ok(Report {
                    batch: Some(plan.batch),
                    applied,
                })
            }
            Err(error) => {
                // Awaited on purpose: dropping would only queue the rollback.
                tx.rollback().await.map_err(Error::Driver)?;
                Err(error)
            }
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

### 16.4 Canonical encoding and checksums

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

    /// Hashes what a migration means, never the SQL a driver renders from it.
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
```

### 16.5 Deterministic ordering and drift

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

### 16.6 Version identity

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

### 16.7 SQLite driver

**Historical excerpt only.** Its `read_only(true)` call can create WAL sidecars. Apply D1 before connecting and refuse uncertain snapshots. See [ADR 0010](adr/0010-execution-safety.md).

```rust
use std::path::{Path, PathBuf};
use std::time::Duration;

use migrater_core::{
    AppliedRow, Checksum, Driver, DriverError, Session, Snapshot, Step, Tx, Version,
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

    async fn read_snapshot(&self) -> Result<Snapshot, DriverError> {
        if !self.path.try_exists()? {
            return Ok(Snapshot::default());
        }
        let mut conn = self.options().read_only(true).connect().await?;
        let snapshot = history(&mut conn).await?;
        conn.close().await?;
        Ok(snapshot)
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

### 16.8 Macro entry points and facade resolution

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

### 16.9 Facade, prelude and registration

```rust
//! The only crate an application depends on.
extern crate self as migrater;

pub use migrater_core::{
    Change, Driver, DynDriver, Error, FileMigration, Migration, MigrationMeta, Migrator, Plan,
    Registry, Report, Result, Snapshot, TransactionMode, Version, parse_toml,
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

### 16.10 CLI parsing behind both binaries

```rust
//! One parser behind both binaries.
use std::ffi::OsString;

use clap::{Args, Parser, Subcommand};

#[derive(Debug, Parser, PartialEq, Eq)]
#[command(version, about = "Database migrations for any project")]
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

/// Cargo runs `cargo db migrate` as `cargo-db db migrate`. Only that one
/// injected word is removed, so a direct `cargo-db migrate` works too.
pub fn parse(name: &str, args: impl IntoIterator<Item = OsString>) -> Result<Cli, clap::Error> {
    let mut args: Vec<OsString> = args.into_iter().collect();
    if args.get(1).is_some_and(|arg| arg == name) {
        args.remove(1);
    }
    Cli::try_parse_from(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(args: &[&str]) -> Command {
        parse("db", args.iter().map(OsString::from))
            .unwrap()
            .command
    }

    #[test]
    fn the_injected_word_is_removed_once() {
        let migrate = Command::Migrate(Preview { dry_run: false });
        assert_eq!(command(&["cargo-db", "db", "migrate"]), migrate);
        assert_eq!(command(&["cargo-db", "migrate"]), migrate);
        assert!(
            parse(
                "db",
                ["cargo-db", "db", "db", "migrate"].map(OsString::from)
            )
            .is_err()
        );
        assert!(
            parse(
                "db",
                ["cargo-db", "migrate:rollback", "--steps", "0"].map(OsString::from)
            )
            .is_err()
        );
    }
}
```

```rust
use std::process::ExitCode;

fn main() -> ExitCode {
    match migrater_cli::parse("db", std::env::args_os()) {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => error.exit(),
    }
}
```

### 16.11 End-to-end lifecycle tests

```rust
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use migrater::prelude::*;
use migrater::{Driver, Error, Migrator, Operation, Sqlite, TransactionMode};
use sqlx::{ConnectOptions, Row, sqlite::SqliteConnectOptions};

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
    assert!(outcomes.iter().any(|o| matches!(o, Err(Error::StalePlan))));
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
    edited.down.clear();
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
```

**When using the historical examples,** split `driver.rs` into `driver/mod.rs` and `driver/dynamic.rs`; move `version.rs` and `checksum.rs` under `id/`; move ordering into `plan/graph.rs` and drift into `plan/drift.rs`; replace the slice's single `_migrater_history` table with the bookkeeping migrations from `contracts/history/sqlite`; add the config argument to `Migrator::new`; and move `register_migrations!` and the prelude into their own files. Keep the tests passing at every move.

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
- Laravel for Rust migrations: https://laravel.com/rust/docs/0.x/migrations.md
- SeaORM running migrations: https://www.sea-ql.org/SeaORM/docs/migration/running-migration/
- refinery README: https://docs.rs/crate/refinery/0.9.1/source/README.md
- crates.io trusted publishing: https://blog.rust-lang.org/2025/07/11/crates-io-development-update-2025-07
