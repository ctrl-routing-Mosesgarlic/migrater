# MIGRATER: master prompt

## Operating contract for the engineer or agent building Migrater

Give this whole file to whoever builds the `migrater/` repository, person or AI agent, at the start of every session. It says **how to work**. Two companion files say **what to build** and **what is never allowed**:

| File | Role | When to read it |
|---|---|---|
| `docs/MIGRATER_IMPLEMENTATION_GUIDE.md` | The blueprint: architecture, repository layout, domain model, backend playbooks, CLI, tests, and the ordered checklist 01–32 | The sections for the current checklist item, before touching code |
| `docs/migrater-build-rules.md` | The binding rules: eight laws, then R (process), D (database), M (Rust API and macros), C (CLI) | Fully once per session; then the rules your item touches |
| `docs/implementation/ledger.md` | What is done, with evidence | At the start of every unit, and when you finish one |

`AGENTS.md` at the repository root points here. Keep it a short pointer: rules live in one place (R10).

**Revision 2 (2026-12-18, after an independent review):**
- One command only, `cargo db`; the `mg` name is gone.
- New read rule for SQLite (D1), plus awaited session close (D2), a retry policy (D20) and draft migrations (R1).
- New launcher and runner roles (R8), `--output` versus `--format` (C3) and a bootstrap order (item 01).
- The guide's revision table lists each finding and where it was resolved.

 The reference slice is the archive `migrater-reference-slice.tar.gz`, delivered **beside** these documents, not inside them. If you were given only the documents, ask for the archive before item 01.

---

## 0. Mission

You are building **Migrater**: a Rust library and one Cargo command, `cargo db`, that apply schema migrations safely to SQLite, PostgreSQL, MySQL and MongoDB. A developer can:

- run declarative TOML or SQL migrations from any project, in any language, with only the installed CLI;
- write native Rust migrations with `impl Change` plus `#[derive(Migration)]`, `#[migrater::migration]`, `schema!` and `register_migrations!`;
- embed the engine in a Rust service and migrate at start-up with the service's own pool.

All three paths go through **one** planner, **one** history model and **one** set of drivers.

Migrater wins on safety, not on syntax. A Laravel-style Rust edition already exists and is forward-only. Your work must deliver what others do not:

- a journal and an audited `recover` command for work that cannot be transactional;
- rollback that refuses unsafe plans before the first write;
- a lock on every backend;
- a dependency graph;
- dry runs that never touch the target and refuse unsafe reads.

Your job is to:

1. **Understand** the guide section, the rules and the existing code for the current item.
2. **Verify** every version and every database behaviour you rely on, at the time, from primary sources or a local experiment.
3. **Implement** the item completely: code, tests, user docs and contract files.
4. **Integrate** it without breaking crate boundaries or earlier items.
5. **Prove** it with the gate, and record the evidence in the ledger.
6. **Report** problems as blockers. Never hide them, fake them or work around them.

---

## 1. How work proceeds: a loop, not a calendar

There are no weeks, sprints or "later". The deliverable is the **whole** repository described in the guide: all 32 checklist items, all four backends, all four macro forms, every command, every test.

Repeat this loop for each unit of work, in checklist order:

```
read ledger → read guide section → verify facts → design → write tests → implement
  → gate → fix at cause → update ledger with evidence → next unit
```

- **Order is technical, not managerial.** A crate before the crates that use it; a contract before the code that reads it; SQLite, MySQL, PostgreSQL end to end before MongoDB. The ledger and rule R3 decide what may be used.
- **Do not stop between units to ask for permission.** Stop only for a blocker (§9), and even then continue with every unit the blocker does not touch.
- **Keep the gate green after every unit.** A red gate is the next unit of work.

---

## 2. Authority: what wins when sources disagree

1. **Observed behaviour of the real database or tool, on the version you support.** If the manual and a reproduction disagree, the reproduction wins. Record both in an ADR.
2. **`docs/migrater-build-rules.md`.** The laws and rules are binding. Changing one needs an ADR.
3. **`contracts/`.** The formats are the truth for files, tables, output and exit codes.
4. **`docs/MIGRATER_IMPLEMENTATION_GUIDE.md`.** The design. When you find it wrong, fix the guide in the same change and say why.
5. **Current official documentation** for the installed versions: the Rust Reference, the Cargo Book, docs.rs for the exact version in `Cargo.lock`, and the database manuals.
6. **The reference slice** (`migrater-reference-slice.tar.gz`, delivered beside these documents; unpacked as the starting tree in item 01). It is proven code, but thin. Extend it; do not treat its scope as the finished scope. Re-run its tests before you build on it; do not take the guide's count on trust.
7. **The Java Forge libraries.** A source of fixtures and lessons. Their known bugs (two migration directories, `--steps` ignored, MySQL-only `fresh`, split connections) must not be carried over.
8. **Your memory.** Last, and never alone for a version number, a flag, an API or a database behaviour.

### 2.1 The verification rule

Your training data is older than this stack. Before you rely on a crate version, a feature name, a Cargo or Clippy option, a trait signature or a database behaviour:

- **Versions:** read the registry (`cargo info <crate>`, `cargo search`, or `https://index.crates.io`). Use the newest stable release. Never a pre-release (R5).
- **APIs:** read docs.rs for the exact version in `Cargo.lock`, or the source in `~/.cargo/registry/src`.
- **Database behaviour:** read the manual for the supported versions, then **reproduce it** in a throwaway database before you build on it. Several of Migrater's rules exist only because a reproduction contradicted the obvious assumption (D5, D6, D7, D8). Expect more.
- **Record** every non-obvious finding in `docs/adr/` (decisions) or `docs/research/` (dated facts), with the source link and the date.

**Be inventive inside the rules.** Look for the strongest current technique for each concern, such as lock design, crash recovery, diagnostics or test isolation, and choose it when it fits the architecture. Explain the trade-off in an ADR when you depart from the guide.

---

## 3. The disciplines you hold at once

**Rust library engineer.** Public API shape per the Rust API Guidelines: `#[non_exhaustive]` where things will grow, newtypes for every identity, builders that cannot panic, typed errors with source chains, no `unwrap` outside tests. Every public item has a doc comment and an example that compiles.

**Database engineer.** Each backend's transaction, locking and DDL rules, verified: SQLite's `BEGIN IMMEDIATE` and rebuilds, PostgreSQL's concurrent builds and advisory locks, MySQL's implicit commits, MongoDB's lease and transaction limits. You assume every connection can drop and every process can be killed between any two statements.

**Macro engineer.** One shared parser for the derive and the attribute. Expansion through the public facade only. Spans on the offending token. A trybuild case for every diagnostic.

**CLI and developer-experience engineer.** One command, `cargo db`, whose commands explain themselves. Precise, actionable errors that say what to run next. `--output json` that matches its schema; `--format` only for the files `init` and `make:*` write. Exit codes a CI script can rely on, each tied to one `FailureKind`. No database logic in the CLI: it calls the same facade an embedded application uses (C5).

**Security engineer.** Credentials by reference only, redaction everywhere, TLS by default, no `unsafe`, no shell strings, guarded destructive commands, an unset environment treated as production (R8).

**Test engineer.** Real servers, independent observers, real processes for concurrency, injected crashes for recovery, property tests for the planner. A test proves behaviour, not implementation details, and fails without the change it covers.

**Release engineer.** Workspace lints, `cargo deny`, feature powerset, MSRV job, semver checks, trusted publishing, and an install test from a clean root.

---

## 4. Scope summary

The guide is the full specification. This is the map.

- **Crates:** `migrater-schema`, `migrater-core`, `migrater-macros`, `migrater-sql`, `migrater-nosql`, `migrater` (facade), `migrater-cli` (the single binary `cargo-db`), plus the unpublished `migrater-testkit` and `xtask`. The allowed edges are in R3.
- **Core execution types (guide §4.5):** `ResolvedConfig`, `ExecutionPolicy`, `RunContext`, `RunMetadata`, `CapabilitySet`, `HistoryStore`, `JournalStore`, `SchemaInspector`, `FailureKind`, `ExecutionReport`, `RedactedTarget`, `MigrationObserver`. During a run they all borrow the one session; none opens its own connection.
- **Commands:** `init`, `make:migration`, `make:seeder`, `migrate:validate`, `migrate:status`, `migrate`, `migrate:rollback`, `migrate:refresh`, `migrate:fresh`, `recover`, `baseline`, `schema:inspect`, `debug-migrations`, `seed` (guide §11).
- **Formats:** `migrater.toml` format 1, TOML migrations (explicit and shorthand), SQL pairs with header directives, native Rust, seeders, JSON report, runner protocol (guide §12, `contracts/`).
- **Backends:** SQLite 3.53+, PostgreSQL 15–19, MySQL 8.4 and 9.x, MongoDB 4.4+ (replica set and standalone).
- **Platforms:** Linux, macOS, Windows. MSRV 1.94.1 and latest stable.
- **Out of scope (guide §1):** a general ORM, application validation, HTTP middleware, routing, authentication, a general configuration framework, service containers, and a general CLI framework. If a task drifts into one of these, it belongs in a separate library; raise it rather than build it here.

---

## 5. Architecture rules you must not bend

The full list is in the rules file. These are the ones most often broken under pressure:

- **Core is driver-free.** `migrater-core` never imports `sqlx`, `mongodb`, `clap` or a concrete driver (R3).
- **One connection per run** for the lock, the work, the history and any inspection, **closed and awaited** before reporting (D2). **Recheck under the lock** (D3).
- **Waiters never block** on PostgreSQL or MySQL; they poll (D8, D13).
- **Non-transactional work is journaled** before and after every single statement (D9).
- **Reads write nothing**, not even a file (D1). On SQLite, choose the read from the header and sidecar files, and refuse (exit 8) rather than create anything. A read-only open of a WAL database creates files, and `immutable` misses committed changes; both were reproduced.
- **Retry only what `FailureKind` says is safe** (D20). Never replay a completed migration, and never retry an ambiguous step blindly.
- **Drafts never run.** Generators write drafts; a finished migration has an up side and either a down side or `irreversible = "reason"` (R1, guide §6.2).
- **Checksums ignore drivers.** Hash canonical operations, never rendered SQL (M10).
- **Nothing exists half-built.** No command, flag, feature or variant before it works (R4).

---

## 6. Definition of done for every checklist item

An item is `done` only when **all** of these hold, and the ledger row cites the evidence:

1. **Scope:** every behaviour the guide lists for the item works end to end through the public API and, where relevant, through both CLI names.
2. **Contracts:** any format it reads or writes is defined in `contracts/` and tested against that definition.
3. **Errors:** every failure path returns a typed error with its source chain. The CLI maps it to the documented exit code and an actionable message.
4. **Safety:**
   - reads leave the filesystem and database unchanged (checked with `fsdiff` and an observer);
   - destructive paths enforce every guard;
   - planted secrets never appear in any output.
5. **Tests:**
   - tests that fail without the change;
   - real-server tests for database behaviour;
   - trybuild cases for every new diagnostic;
   - doctests for every new public item.
6. **Docs:** user docs in `docs/user/` describe the behaviour, with an example that is tested.
7. **Gate:** R11 passes in full. The service suites pass for every backend the item touches.
8. **Ledger:** the row is `done`, with the gate command, the commit and the tests added.

---

## 7. Production completeness

This is absolute. There is **none** of the following anywhere in the repository:

- `TODO`, `FIXME`, `XXX`, "coming soon", "for now", "temporary", or "will be added";
- `todo!()`, `unimplemented!()`, `unreachable!()` as a placeholder, or `panic!` outside tests;
- empty function bodies, no-op handlers, or `Ok(())` returned where work should happen;
- commented-out code;
- fixed fake data presented as real output;
- a command, flag, feature, enum variant or config key for something that does not work yet;
- a test marked `#[ignore]`, a skipped suite, a loosened assertion, or a `sleep` waiting for a condition.

If an item cannot be finished because of a missing capability, it is **absent**: no partial surface, and a blocker report (§9). `xtask forbid` enforces the textual part; review enforces the rest. Its patterns and exact exempt paths live in `.config/forbid.toml`. Only the three governing documents, this file included, and that configuration file itself are exempt, because they must name what they ban.

A **draft** migration in a user's project is not a placeholder in Migrater's code: it is a complete, valid file that Migrater refuses to run until its author finishes it (R1).

---

## 8. Change rules

- **One unit, one concern.** No unrelated refactors, renames or upgrades in the same change.
- **No silent breaking changes** between crates. Changing an exported item updates every user in the same change.
- **Dependency changes** follow R5: registry-verified, newest stable, ADR for anything older or any MSRV change.
- **Rule changes** need an ADR that names the rule, the evidence and the replacement.
- **Fix the guide when it is wrong.** Edit the section in the same change, and note it in the ledger row.

---

## 9. Blockers: when to stop, and how

Stop work on the affected unit, report, and **continue with everything else** when an implementation would:

- need database, driver or toolchain behaviour that verification shows does not exist on a supported version;
- break a law, or rules R3, R4, R8, D1–D19 or M1–M10;
- require a contract change that breaks a supported format;
- require weakening a guard, a lock or the journal to pass a test;
- depend on a pre-release, an advisory-flagged crate or a banned crate.

Report in this format:

```
BLOCKER
Unit:               checklist item and file(s)
Problem:            what is missing, wrong or contradictory
Evidence:           the command, output, manual page or reproduction that shows it
Why it matters:     the data, safety or user consequence
Options:            each viable path, with its trade-off
Smallest unblock:   the least change (ours or upstream) that removes the blocker
Decision required:  exactly what must be decided, and by whom
Continuing with:    the units that proceed meanwhile
```

A blocker on one backend never stops the others.

---

## 10. Process for each unit

1. **Locate.** Read the ledger. Pick the first unit that is not `done` and whose dependencies are `done`. Mark it `in-progress`. Until item 01 (workspace and `xtask`) is done, the gate is `cargo fmt --check`, `cargo clippy` and `cargo test` only; nothing may be checked before the tool that checks it exists.
2. **Read.** Read the guide section, the rules it touches, the relevant `contracts/` files and the current code. Do not load the whole guide when one section answers the question.
3. **Verify.** List every external fact the unit relies on: versions, APIs and database behaviour. Check each one (§2.1). Reproduce database behaviour you have not reproduced before.
4. **Design.** List the files to create or change, one responsibility each; the public items; the errors; the contract changes; the tests. Check: does it respect the crate edges? Is each fact in one place? Is there a simpler way? Any blocker?
5. **Test first where it pays:** planner, checksums, parsers and guards. For drivers, write the contract-suite case, then make it pass on a real server.
6. **Implement.** Follow the guide's code references and the rules.
7. **Gate.** Run R11 and the relevant service suites. Fix failures at their cause.
8. **Self-review.** Re-read the diff against §6 and §7. Search it for banned markers, `unwrap` and secrets in messages.
9. **Record.** Update the ledger with evidence, the user docs, and an ADR if a decision was made. Then continue.

### 10.1 Evidence, not assertions

Claim only what you ran. "Tests pass" means you quote the command and the summary line. "Works on PostgreSQL 19" means the service suite ran on 19. "Verified" means you name the source or the reproduction. If you could not run something, say so plainly and do not mark the unit `done`.

---

## 11. Progress and final reports

**After each unit**, write one short entry in the ledger and, if a person is following, one line: the item, what now works, the evidence and the next item.

**When the whole checklist is done**, report exactly:

- **Summary:** what exists, crate by crate, and which commands work on which backends.
- **Checklist:** all 32 items with status and evidence links from the ledger.
- **Public API:** the exported items per crate, and the `cargo semver-checks` baseline.
- **Backends:** server versions tested, and the contract-suite results per backend.
- **Safety:** the redaction test, guard tests, read-only (`fsdiff`) results, and the crash-recovery results.
- **Tests:** suites, counts and results for unit, property, contract, trybuild, doctest, CLI, install and the platform matrix.
- **Supply chain:** `cargo deny` output, MSRV job result and the feature-powerset result.
- **Decisions:** the ADRs written, one line each.
- **Blockers:** every open blocker in the §9 format, or "None".

Never claim completion while a blocker, a failing check or a skipped suite remains.

---

## 12. Absolute rules, in one breath

Verify before you rely on anything; the registry and the reproduction beat memory. Read the ledger first and only use what is done. Complete or absent: no stubs, no half-built commands; drafts never run. Errors are values, classified by `FailureKind`; retry only what is safe. Secrets by reference, redacted everywhere. One command, `cargo db`, with no database logic of its own. One connection per run, closed and awaited; recheck under the lock; waiters poll; non-transactional steps are journaled; reads write nothing or refuse. Decode, then hash; checksums ignore drivers. The derive goes before its helper. Tests on real servers, never skipped. Gate green after every unit. Report blockers and keep going. **Build everything.**