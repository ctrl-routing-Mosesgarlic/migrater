# Recovery

Some steps cannot run inside a transaction: PostgreSQL `CREATE INDEX CONCURRENTLY`, every MySQL DDL statement, MongoDB index builds, and SQLite table rebuilds. Migrater runs them one statement at a time and writes a journal row before (`intent`) and after (`outcome`) each one.

If a run stops between the two (a crash, a killed process, a lost connection), the journal holds an intent without an outcome. The next run of any writing command refuses with exit code 5 and names the step:

```text
error: an earlier run stopped part-way through add_phone (up statement 2); run `cargo db recover` before anything else
```

`cargo db recover` lists the interrupted steps, each with the statement it stopped at and how many before it are kept, and the three choices. Look at the database first (`cargo db schema:inspect`), then pick one:

- `cargo db recover --resume` runs the step's remaining statements. It first checks the schema: if the interrupted statement's effect is fully present, it continues after it; if it is absent, it runs it again. If the schema cannot tell (raw SQL, a data update), it refuses and asks for one of the two marks.
- `cargo db recover --mark-applied --confirm` records the migration as finished, after you completed it by hand.
- `cargo db recover --mark-rolled-back --confirm` records it as never started, after you undid it by hand.

`migrate:fresh` is one transaction on SQLite and PostgreSQL, as far as the migrations allow, so a failure or a kill leaves everything as it was. On MySQL and MongoDB a dropped table cannot come back. If a fresh stops after its first drop, `cargo db recover --resume --confirm` drops the rest and empties the history, and `migrate` builds everything again. It needs the same guards as `migrate:fresh`.

If a SQLite run is killed, reading commands exit with 8 until SQLite has undone it. Run `cargo db migrate` again: a command that writes does that first. For up to a minute it may exit with 4, until the lock of the killed run expires.

If a resume itself fails, fix the cause and run `cargo db recover --resume` again. It carries on from the statement that failed and does not repeat earlier ones.

**In production** the two marks need the name of the migration you checked: `cargo db recover --mark-applied --migration add_phone --confirm`. They drop nothing, so this works without `allow_destructive`. Look at the database first: Migrater takes your word for it.

Each choice writes a `recover` row to the journal naming it. A clean failure of a migration's first statement changed nothing, so it does not block the next run or a `baseline`. If that is not certain, it does: a procedure that may have committed, native code outside a transaction, or a MongoDB update that failed after it had begun. `migrate:status` then shows `ambiguous`. Look at the database and use one of the marks.

PostgreSQL leaves an invalid index behind when a concurrent build fails. Migrater drops the one its own statement left, so the next run can build it again. If it finds an older one with that name, or cannot drop it, it names the index and the command that removes it.

A file that holds `COMMIT` or `ROLLBACK` ends the transaction Migrater runs it in. If it fails after that, part of it is kept; the message says so, and `recover` is needed.
