# 0020. The macros crate may use the facade as a dev-dependency

Status: accepted. Date: 2026-12-18. Rules: R3 (amended), M6.

## Context

Guide §5 places the trybuild cases in `crates/migrater-macros/tests/ui`, and M6 requires a case for every diagnostic. Every expansion names `::migrater::…`, so a UI case only compiles with the facade available. R3 allowed `migrater-macros` no workspace crate at all, and `xtask boundaries` checks every dependency kind.

## Decision

`migrater-macros` may depend on `migrater` as a **dev-dependency only**, like `migrater-testkit`. R3 says so in its row, and `xtask boundaries` rejects the edge as a normal or build dependency for every row marked "dev-dependency only". Cargo allows the cycle because dev-dependencies are not part of the published graph.

## Consequences

The UI cases sit where the guide puts them. Cargo refuses one crate twice under two names in one dependency table, so the renamed-dependency case (M4) lives in `examples/native-runner`, which depends on `mig = { package = "migrater" }` and is built in CI.
