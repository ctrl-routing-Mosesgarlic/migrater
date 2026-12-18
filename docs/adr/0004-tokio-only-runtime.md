# 0004. Tokio is the only runtime

Status: accepted. Date: 2026-12-18. Rules: R5.

## Context

`mongodb` 3.11.0 runs on Tokio only. Supporting a second runtime would make the `sqlx` runtime features non-additive.

## Decision

Tokio everywhere: `sqlx` with `runtime-tokio`, the drivers' poll loops use `tokio::time::sleep`, and the CLI builds a current-thread Tokio runtime. Core stays runtime-free: its futures are plain `Future`s.

## Consequences

An application on another runtime must spawn the migration on a Tokio runtime.

## Sources

- https://docs.rs/crate/mongodb/3.11.0 (2026-12-18)
