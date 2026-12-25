# 0021. A journaled migration always has an open step until it is finished

Status: accepted. Date: 2026-12-25. Rules: D9, D20. Extends ADR 0018.

## Context

The journal wrote the outcome of statement *n* and then, separately, the intent of statement *n + 1*. A process killed between the two left no open step and no history row, so half a migration was shown as pending. A failed `recover --resume` left two open steps, and the next resume repeated statements that had already run. A SQLite rebuild was rendered before the statements ahead of it had run, so a second rebuild of one table could not see the first.

## Decision

- The outcome of one statement and the intent of the next are written in one transaction. On a MongoDB standalone server, which has no transactions, the intent is written first.
- The last outcome is written with the history row, history first where there is no transaction.
- `recover --resume` uses the same code as a normal run. It writes its own first intent, then closes the steps it took over. When two steps are open for one migration, the earliest decides and both are closed.
- Statements are counted before the first write with `Driver::preview` and rendered when their turn comes, so `preview` and `Session::statements` must return the same number.
- If a statement ran but its outcome could not be written, for whatever reason, the result is an ambiguous outcome (exit 5): the open step needs `recover`.
- Every run gets its own run id, also when one `Database` handle starts several.

## Consequences

A crash at any point before the last write blocks the next run until `recover`. A migration that fails while rendering a later statement is now journaled as a failed step, because earlier statements did run.
