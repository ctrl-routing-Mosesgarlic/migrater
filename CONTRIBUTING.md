# Contributing

[How to update Migrater](docs/UPDATING.md) gives the steps for every change, in order. This page explains the tools they use.

## The gate

Run from the workspace root after every change (rule R11). Everything must pass.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo nextest run --workspace --all-features --locked
cargo test --workspace --doc --all-features --locked
cargo hack check --workspace --feature-powerset --depth 2 --all-targets --locked
cargo deny check
cargo run -p xtask -- forbid boundaries ledger contracts
```

`cargo hack` checks all targets instead of using `--no-dev-deps` (ADR 0014). Install the tools at the versions in `.config/tools.toml`.

## Service suites

`cargo xtask services up` starts PostgreSQL, MySQL and MongoDB (replica set and standalone) from binaries on your PATH and writes their URLs to `target/services/env`. Then:

```sh
source target/services/env
cargo test -p migrater-testkit --all-features --test services
cargo xtask services down
```

With `CI=true`, a suite whose URL is unset fails instead of skipping (R9).

## Contracts

Formats live in `contracts/` (R6). After changing one, run `cargo xtask contracts --write` to regenerate `crates/migrater-cli/src/exit.rs` and the contract copies the crates embed (ADR 0017); `cargo xtask contracts` fails on any drift.

## Ledger and ADRs

Each checklist item has a row in `docs/implementation/ledger.md`. A row becomes `done` only in the commit that finishes it, with the gate and the commit hash as evidence (R2). A decision that departs from the guide, an older dependency pin or a rule change needs an ADR in `docs/adr/` (template: `0000-template.md`).
