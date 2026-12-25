# Recovery

Some steps cannot run inside a transaction: PostgreSQL `CREATE INDEX CONCURRENTLY`, every MySQL DDL statement, MongoDB index builds, and SQLite table rebuilds. Migrater runs them one statement at a time and writes a journal row before (`intent`) and after (`outcome`) each one.

If a run stops between the two (a crash, a killed process, a lost connection), the journal holds an intent without an outcome. The next run of any writing command refuses with exit code 5 and names the step:

```text
error: an earlier run stopped part-way through add_phone (up statement 2); run `cargo db recover` before anything else
```

`cargo db recover` lists the interrupted steps and the three choices. Look at the database first (`cargo db schema:inspect`), then pick one:

- `cargo db recover --resume` runs the step's remaining statements. It first checks the schema: if the interrupted statement's effect is fully present, it continues after it; if it is absent, it runs it again. If the schema cannot tell (raw SQL, a data update), it refuses and asks for one of the two marks.
- `cargo db recover --mark-applied --confirm` records the migration as finished, after you completed it by hand.
- `cargo db recover --mark-rolled-back --confirm` records it as never started, after you undid it by hand.

If a resume itself fails, fix the cause and run `cargo db recover --resume` again. It carries on from the statement that failed and does not repeat earlier ones.

Each choice writes a `recover` row to the journal naming it. A clean failure of a migration's first statement changed nothing, so it does not block the next run.

PostgreSQL leaves an invalid index behind when a concurrent build fails. Migrater checks `pg_index.indisvalid` after every concurrent build and stops with the index name; drop it with `DROP INDEX CONCURRENTLY`, then `recover`.
