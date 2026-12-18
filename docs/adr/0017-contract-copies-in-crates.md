# 0017. Contract files are copied into the crates that embed them

Status: accepted. Date: 2026-12-18. Rules: R6, R10.

## Context

`include_str!` of `contracts/history/...` from outside a crate's directory compiles in the workspace but fails `cargo package`, because published crates contain only their own files.

## Decision

`cargo xtask contracts` copies `contracts/history/{sqlite,postgres,mysql}` into `crates/migrater-sql/contracts/` and `contracts/history/mongodb` into `crates/migrater-nosql/contracts/`, and generates `crates/migrater-cli/src/exit.rs` from `contracts/exit-codes.toml`. In check mode it fails on any difference, so the copies are generated files that are never edited by hand.

## Consequences

`contracts/` stays the single source of truth; every published crate is self-contained.
