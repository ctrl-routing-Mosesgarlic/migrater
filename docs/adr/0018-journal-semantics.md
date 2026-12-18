# 0018. What an unfinished journal entry means

Status: accepted. Date: 2026-12-18. Rules: D9, D20.

## Decision

- An open step is an `intent` row with no `ok` outcome and no `recover` row for the same run, version and step.
- A clean failure (`outcome = failed`) of a migration's first journaled statement changed nothing and does not block the next run. Any other open step (no outcome, `ambiguous`, or `failed` after earlier statements succeeded) blocks every write, including a no-op `migrate`, with exit 5 until `recover` resolves it.
- Project-wide work (`migrate:fresh`, seeders) is journaled with version 0.
- In a transactional step, intent, operations, history row, inventory changes and outcome share the transaction. In a journaled step, the outcome of the last statement and the history row share one small transaction.
- A cancelled journaled run writes an intent and a `failed` outcome for the statement it did not start, so partial work blocks until `recover`.

## Consequences

`recover --resume` re-runs only statements whose effect the schema does not already show; `--mark-applied` and `--mark-rolled-back` record the operator's choice in a `recover` journal row.
