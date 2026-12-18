# 0009. Bootstrap the contracts within items 01 and 02

Accepted on 2026-12-18. Applies to R1–R6, R9–R11 and checklist items 01–02.

## Decision

Item 01 needs a test runner and the forbidden-marker check before the general workspace work in 02. Create the smallest shared bootstrap for both items. The unpublished `migrater-testkit` hosts executable examples and disposable database tests. The unpublished `xtask` checks repository policy. Keep both rows in progress until each has its own evidence. Keep the original 32-item order.

Record the seven intended published crates as absent. Add each member with its first working implementation. Empty public crates would violate R1 and R4. Test-only dependencies on external libraries let the testkit inspect real databases independently. The R3 limit on dependencies between workspace crates still applies.

## Checks and evidence

- R1 scans tracked files and nonignored additions from the workspace. Only the rules, guide and master prompt quote the banned markers as instructions and have exact path exemptions. New documentation and fixture files remain checked.
- R2 requires an actual implementation commit for completed work. Add its hash and gate evidence in a later ledger update. The ledger contains no illustrative completion rows. The historical reference archive is unavailable and cannot establish current test results.
- R6 and R10 distinguish paired SQL migrations from paired JSON definitions for MongoDB. Only SQLite has executable bookkeeping in this bootstrap. The [contract map](../../contracts/README.md) states which formats have tests.
- R11 uses `cargo hack check --workspace --feature-powerset --depth 2 --all-targets --locked`. With cargo-hack 0.6.48, `--no-dev-deps` rewrites manifests and strips every dependency of the integration harness. Cargo then rejects the changed graph under `--locked`. Checking all targets includes the contracts and preserves the lockfile.
- Apply all local gate checks to existing members. Each backend must pass its own real service suite once introduced. Schema validation, rendered text and reference tests cannot establish driver support.

## Dependency record

Cargo resolved the bootstrap on 2026-12-18. [Cargo.lock](../../Cargo.lock) records the registry checksums and transitive graph. Direct resolutions were clap 4.6.10, jsonschema 0.66.1, serde 1.0.230, serde_json 1.0.157, sha2 0.11.3, sqlx 0.9.1, tempfile 3.27.0, thiserror 2.0.21, tokio 1.54.2 and toml 1.2.3+spec-1.1.0. Local execution used Rust 1.99.1 and Cargo 1.99.0. The declared minimum toolchain still needs its independent CI run.
