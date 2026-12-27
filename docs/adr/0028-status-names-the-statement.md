# 0028. The status names the statement

Status: accepted. Date: 2026-12-27. Rules: R6, D9.

## Context

A migration that runs outside a transaction can stop with some of its statements kept. The journal knows which, and the documentation promised that `migrate:status` tells. It printed only `failed`.

## Decision

A step in report v1 may have `statement`, the one it stopped at, and `kept`, how many before it ran. As in ADR 0027 the format number stays 1, because both are optional and no other report changes. The library gives the same through `status_with_steps`; `StatusRow` and `status` are as before, so programs that use them still compile.

There is no such answer for a migration that runs in a transaction. Migrater sends that file whole, so if it ends its own transaction, nobody can say which statement was last.
