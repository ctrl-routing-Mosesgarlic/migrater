# 0025. A named step can be marked in production

Status: accepted. Date: 2026-12-26. Rules: R8, D9. Changes the guard of `recover --mark-*`.

## Context

`recover --mark-applied` and `--mark-rolled-back` had the guards of a destructive command, so production refused them. `--resume` cannot judge raw SQL. An interrupted raw step in production, where it matters most, therefore had no way out except writing a false environment into the configuration.

## Decision

A mark drops nothing. It writes down what a person has checked. It is allowed in one of two ways:

- with all the guards of R8, as before; or
- for one migration that the person names, with `--migration NAME --confirm`, in any environment and without `allow_destructive`.

The name must be that of an interrupted migration. If it is not, nothing is written and the message lists the ones that are. The journal keeps the choice, as before.

An interrupted `migrate:fresh` keeps the guards of R8 in every case, because it drops tables.

## Consequences

`migrate:fresh`, `migrate:refresh`, `migrate:rollback` and `baseline` are still refused in production.
