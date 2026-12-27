# 0027. The report of a failure says why

Status: accepted. Date: 2026-12-27. Rules: R6, D20.

## Context

With `--output json` a failed command printed only its exit code. The reason was on stderr, as text for people.

## Decision

Report v1 gets an optional object `error`: `kind` (a name from `contracts/exit-codes.toml`), `reason`, and where they are known `migration`, `line` and `details`. It is there only when a command fails.

The format number stays 1. A report of a command that succeeds is unchanged, and a reader that looks up fields by name is not affected. A reader that validates failures against an old copy of the schema needs the new copy, because the schema allows no unknown fields. A launcher and a runner of different versions still work together: the launcher passes on what the runner sent.

A step may also be named `migrate:fresh`, which `recover` already reported for an interrupted fresh.

## Consequences

The database's own sentence is now on stdout too. It was already on stderr and holds no address or password.
