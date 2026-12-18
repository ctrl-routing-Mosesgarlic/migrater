# Migrater implementation ledger

The [ordered checklist](../MIGRATER_IMPLEMENTATION_GUIDE.md#15-ordered-build-checklist-0132) defines the work. [ADR 0009](../adr/0009-contract-bootstrap.md) defines the bootstrap exception. The [regression map](../../contracts/README.md) identifies the production tests required at each increment.

Item 01 unpacked the reference slice (`migrater-reference-slice.tar.gz`, guide §16) as the starting tree, beside the two unpublished tools. The slice crates are the seed for the items marked ✦ and cover only `CreateTable`, `DropTable` and `RawSql` on SQLite. No implementation commit has been recorded. R2 requires the passing R11 gate and a verifiable implementation commit before completion.

| Unit | Scope | Status | Evidence | Tests added |
|---|---|---|---|---|
| crate: migrater-schema | crates/migrater-schema | in-progress | reference slice, cargo test --workspace --locked | lifecycle (via facade) |
| crate: migrater-core | crates/migrater-core | in-progress | reference slice, cargo test --workspace --locked | version, checksum |
| crate: migrater-macros | crates/migrater-macros | in-progress | reference slice, cargo test --workspace --locked | meta::names_follow_the_type |
| crate: migrater-sql | crates/migrater-sql | in-progress | reference slice, cargo test --workspace --locked | lifecycle (SQLite read strategy) |
| crate: migrater-nosql | crates/migrater-nosql | absent | — | — |
| crate: migrater | crates/migrater | in-progress | reference slice, cargo test --workspace --locked | lifecycle (15 cases) |
| crate: migrater-cli | crates/migrater-cli | in-progress | reference slice, cargo test --workspace --locked | the_injected_word_is_removed_once |
| crate: migrater-testkit | crates/migrater-testkit | in-progress | cargo xtask contracts | formats, lifecycle, safety |
| crate: xtask | crates/xtask | in-progress | cargo test -p xtask | forbidden_edges_and_invalid_metadata_fail |
| 01 | Bootstrap the workspace and its checks | in-progress | cargo xtask forbid boundaries ledger | xtask checks, policy doctest, reference slice (19 tests) |
| 02 | Capture existing behaviour as fixtures | in-progress | cargo xtask contracts | [Investigation cases](../../contracts/README.md) |
| 03 | Prove the Cargo entry point | absent | — | — |
| 04 | Resolve a project consistently | absent | — | — |
| 05 | Offline initialisation and generation | absent | — | — |
| 06 | Public domain model | absent | — | — |
| 07 | Schema builder | absent | — | — |
| 08 | Standalone definitions | absent | — | — |
| 09 | Reproducible identity | absent | — | — |
| 10 | Deterministic planning | absent | — | — |
| 11 | Typestate | absent | — | — |
| 12 | Asynchronous driver boundary | absent | — | — |
| 13 | SQLite and bookkeeping | absent | — | — |
| 14 | Read-only CLI workflows | absent | — | — |
| 15 | Atomic apply | absent | — | — |
| 16 | Rollback and refresh | absent | — | — |
| 17 | Guarded fresh | absent | — | — |
| 18 | Recoverable non-transactional execution | absent | — | — |
| 19 | PostgreSQL | absent | — | — |
| 20 | MySQL | absent | — | — |
| 21 | Document operations and MongoDB | absent | — | — |
| 22 | Feature isolation | absent | — | — |
| 23 | Native migrations without macros | absent | — | — |
| 24 | Derive | absent | — | — |
| 25 | Attribute macro | absent | — | — |
| 26 | Schema macro | absent | — | — |
| 27 | Declarative registration | absent | — | — |
| 28 | Seeders | absent | — | — |
| 29 | Reporting and failure handling | absent | — | — |
| 30 | Adoption | absent | — | — |
| 31 | Compatibility suite | absent | — | — |
| 32 | Package and release | absent | — | — |

## Local verification on 2026-12-18

The R11 commands passed on the two support members with Rust 1.99.1. Nextest ran 22 contract cases and one repository check with zero skips. Cargo ran one additional doctest. The contract gate repeats the same 22 cases. Formatting, Clippy with warnings denied, locked feature checks and all four xtask checks passed. Cargo Deny passed advisories, bans, licenses and sources with warnings for unused license allowances. See the [bootstrap decision](../adr/0009-contract-bootstrap.md) for the toolchain and gate scope.

SQLite ran against disposable files and in-memory databases. PostgreSQL, MySQL and MongoDB were not exercised. The runner and both Cargo names have contract-level parsing tests only.

## Evidence still required

- **01** has the reference slice unpacked and merged into the workspace. It still needs the remaining members (`migrater-nosql`), `rust-toolchain.toml`, `rustfmt.toml`, `.config/forbid.toml` with the exempt paths, ADRs 0001–0008 and 0011–0013, the CI workflows, clean-checkout evidence and the gated commit.
- **02** retains the seven prototype cases and the investigation regressions. Record the gated implementation commit after review.
- **03–32** require their own implementations, documentation and gates. The names of planned crates reserve no registry names and expose no user commands.
