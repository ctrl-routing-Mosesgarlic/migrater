# 0007. An unset environment counts as production

Status: accepted. Date: 2026-12-18. Rules: R8.

## Decision

A connection without `environment` in `migrater.toml` is treated as `production`, so `migrate:fresh`, `migrate:refresh`, `migrate:rollback`, `recover --mark-*` and `baseline` refuse on it (exit 6) even with `--confirm` and `allow_destructive = true`. An unknown value is a configuration error (exit 7).

## Consequences

`cargo db init` writes `environment = "development"` for a local SQLite file and leaves it commented out for remote databases.
