# 0001. MSRV 1.94.1, edition 2024, resolver 3

Status: accepted. Date: 2026-12-18. Rules: R5.

## Context

R5 sets `rust-version` to the highest MSRV among dependencies. Read from `index.crates.io` on 2026-12-18: `mongodb` 3.11.0 declares `rust-version = "1.94.1"`, the highest of the set in guide §3 (`sqlx` 0.9.1 needs 1.94.0, `cargo-deny` 0.22.3 needs 1.95 but is a tool, not a dependency). Rust 1.100.1 is the current stable release (`static.rust-lang.org/dist/channel-rust-stable.toml`, dated 2026-11-27).

## Options

- 1.94.1: the true floor of the dependency graph.
- The current stable: simpler, but excludes users for no technical reason.

## Decision

`[workspace.package] rust-version = "1.94.1"`, `edition = "2024"`, and `resolver = "3"` set explicitly in the virtual workspace. `rust-toolchain.toml` pins 1.100.1 for development; CI builds on both.

## Consequences

`msrv.yml` runs the suite on 1.94.1. Raising the MSRV needs a new ADR naming the dependency that requires it.

## Sources

- https://index.crates.io/mo/ng/mongodb (2026-12-18)
- https://static.rust-lang.org/dist/channel-rust-stable.toml (2026-12-18)
