# 0026. A named database can be adopted in production

Status: accepted. Date: 2026-12-27. Rule: R8. Changes the guard of `baseline`, as ADR 0025 did for `recover`.

## Context

`baseline` had the guards of a destructive command, so production refused it. But adopting a database that is in use is what it is for, and it drops nothing: it writes history rows. The real danger is adopting the wrong database.

## Decision

`baseline` is allowed in one of two ways:

- with all the guards of R8, as before; or
- with `--database NAME --confirm`, in any environment and without `allow_destructive`. `NAME` must be the database that the connection leads to, or the file name for SQLite. Any other name refuses, and the message says where the connection leads.

Every other check stays: the history must be empty, and what can be checked must match.

## Consequences

`migrate:fresh`, `migrate:refresh` and `migrate:rollback` are still refused in production.
