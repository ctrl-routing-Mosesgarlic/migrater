# 0023. MySQL keeps the journal append-only without triggers

Status: accepted. Date: 2026-12-25. Rules: D9, D14, R8. Changes `contracts/history/mysql`.

## Context

The MySQL bookkeeping created two triggers that refused `UPDATE` and `DELETE` on `_migrater_journal`. With binary logging on and `log_bin_trust_function_creators` off, MySQL lets only an account with `SET_ANY_DEFINER` or `SUPER` create a trigger. Binary logging is on by default ([manual](https://dev.mysql.com/doc/refman/8.4/en/stored-programs-logging.html)). An ordinary account therefore got error 1419 on its first migration, and some of the tables stayed behind.

The tests hid this: they connected as `root`, with the binary log on.

## Options

| Option | Why not, or why |
|---|---|
| Ask for more rights, or for `log_bin_trust_function_creators` | Not a fix. MySQL itself calls the setting "less safe", and many users cannot change it |
| Take `UPDATE` and `DELETE` away from the account | It owns the database, and Migrater needs those rights on its other tables |
| Drop the triggers and rely on Migrater only ever inserting | Works, but a mistake made by hand could erase an interrupted step unnoticed |
| A foreign key that refers to every journal row | **Chosen.** It needs only the `REFERENCES` right, which `_migrater_objects` already needs |

## Decision

Internal migration 2 for MySQL adds:

- `seal`, a stored generated column on the journal: the SHA-256 of all its other columns except `id`;
- `_migrater_journal_seals`, with one row per journal row and a foreign key to `(id, seal)`, `ON DELETE RESTRICT ON UPDATE RESTRICT`.

InnoDB "rejects the delete or update operation for the parent table" ([manual](https://dev.mysql.com/doc/refman/8.4/en/create-table-foreign-keys.html)), so a sealed row cannot be deleted, and no column can be changed, because that would change `seal` or `id`. Migrater writes a row and its seal in one transaction.

Migration 1 no longer creates the triggers. It is edited, not only followed, because it could not run for the accounts this is about, and no version has been published. Migration 2 seals rows that already exist and drops the old triggers when it can see them.

Bookkeeping can now stop after any statement and be finished by the next run. Reading a database whose history table exists without its journal gives an empty history, because nothing can have been recorded yet.

## What the guarantee is now

- Refused, for every account: changing or deleting a journal row, and also `TRUNCATE` and `DROP TABLE` on the journal, which the triggers did not stop.
- Not stopped, before or now: someone who means to do it. They can delete the seal first or switch `foreign_key_checks` off, as they could drop a trigger.
- `_migrater_history` never had triggers. Its checks and unique keys are unchanged, and rolling back deletes its rows on purpose.

PostgreSQL and SQLite keep their triggers, which a table's owner may create there.

## Consequences

- MySQL has one more bookkeeping table, and each journal entry writes one more small row.
- A database upgraded to internal version 2 is refused by an older Migrater.
- The MySQL suites run as an account with rights on its own database only, and fail if the server has the binary log off or trusts function creators.
- A user's own migration that creates a trigger still needs the rights MySQL asks for.
