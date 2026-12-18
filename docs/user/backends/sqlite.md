# SQLite

Tested with the bundled SQLite (3.53) through SQLx 0.9.1.

- **Locking:** a lease row in `_migrater_lock`, and `BEGIN IMMEDIATE` for every write transaction, so a competing runner never reads the history it is about to change.
- **Batches are atomic:** a whole `migrate` batch runs in one transaction; a failure leaves no partial schema and no history.
- **Reads create nothing:** `migrate:status`, `migrate:validate`, `schema:inspect` and every `--dry-run` choose their read from the file header and the `-wal`, `-shm` and `-journal` files, and refuse with exit 8 instead of creating any file.
- **Types:** `string(n)` is `TEXT` with a `length` check, booleans are `INTEGER` checked to 0 or 1, auto-increment ids are `INTEGER PRIMARY KEY AUTOINCREMENT`, `json` is `TEXT` checked with `json_valid`.
- **Table rebuilds:** changing a column, adding a primary key, foreign key or check, or dropping a constraint uses the 12-step rebuild with foreign keys switched off before the transaction and checked before commit. These steps run journaled, one rebuild at a time; `ON DELETE CASCADE` children survive.
