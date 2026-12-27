# Commands

Every command is `cargo db <command>`. Global flags: `--config PATH`, `--connection NAME`, `--path DIR` (migrations directory), `--output human|json`, `--verbose`, `--lock-wait DURATION` (`30s`, `500ms`, `2m`), `--no-color` (also `NO_COLOR`).

| Command | Writes | Guards | What it does |
|---|---|---|---|
| `init [--backend sqlite\|postgres\|mysql\|mongodb] [--format toml\|sql]` | files | refuses to overwrite | Writes `migrater.toml`, `database/migrations` and `database/seeders` |
| `make:migration <name> [--format toml\|sql]` | files | exclusive create | A draft with a unique UTC version, bumped a second on collision |
| `make:seeder <name> [--format toml\|sql]` | files | exclusive create | A draft seeder |
| `migrate:validate [--offline]` | nothing | read-only | Registry, graph, capabilities and, with a connection, history drift. Drafts are warnings, and so are statements that would fail in the transaction they get, such as `CREATE INDEX CONCURRENTLY` or `VACUUM`, and a `BEGIN`, `COMMIT` or `ROLLBACK` in a file |
| `migrate:status` | nothing | read-only | Every migration: pending, applied (batch, time), changed, missing, interrupted, failed, ambiguous, out of order, draft. For one that stopped part-way outside a transaction, also the statement and how many before it are kept (in JSON `statement` and `kept`) |
| `migrate [--dry-run] [--seed] [--allow-out-of-order]` | yes | lock | Applies pending migrations as one batch |
| `migrate:rollback [--steps N] [--dry-run] --confirm` | yes | destructive | Undoes the last N batches (default 1) in recorded order |
| `migrate:refresh [--seed] [--dry-run] --confirm` | yes | destructive | Every batch down, then everything up as batch 1 |
| `migrate:fresh [--seed] [--dry-run] --confirm` | yes | destructive | Drops only objects Migrater created, resets history, applies everything. Refuses, before it writes, when an object from raw SQL would stay and could not be created again: name it with `owns`, or write SQL that can run twice |
| `recover [--resume\|--mark-applied\|--mark-rolled-back] [--migration NAME] [--confirm]` | yes | destructive for `--mark-*`, or the migration's name | Resolves steps an earlier run left unfinished ([recovery](recovery.md)) |
| `baseline --version V [--accept-unverified] [--database NAME] --confirm` | yes | destructive, or the database's name | Records an existing database as migrated up to V after checking it ([baseline](baseline.md)) |
| `schema:inspect` | nothing | read-only | Actual tables, columns, indexes and constraints, or collections and indexes |
| `debug-migrations` | nothing | read-only | Configuration, discovery, order, capabilities and history, all redacted |
| `seed [name] [--rerun] [--dry-run]` | yes | lock | Seeders in dependency order, each recorded once |

A destructive command needs `--confirm`, a connection with `allow_destructive = true`, and an environment that is not `production`; an unset environment counts as production. Before running it prints the target, the environment and what it affects.

`--output` is the shape of what a command prints. With `json`, stdout carries exactly one document matching `contracts/report.v1.schema.json`, and diagnostics go to stderr. A command that fails adds `error`, with `kind`, `reason` and, where they are known, `migration`, `line` and `details`: `{"kind":"transaction_aborted","migration":"c","line":4,"reason":"relation \"x\" does not exist","details":["Nothing of `c` was kept."]}`. `migrate:validate` that finds drift and `recover` that lists open steps report those in `steps` instead. `--format` exists only on `init` and `make:*`, where it is the format of the files written.

## Exit codes

| Code | Name | Meaning |
|---|---|---|
| 0 | `ok` | Done, including "nothing to do" |
| 1 | `execution_failed` | A step failed and was rolled back or recorded as failed |
| 2 | `usage` | Bad arguments |
| 3 | `refused_plan` | Validation or drift: edited, missing, cycle, out of order, drafts present |
| 4 | `contention` | The lock was not acquired within the lock wait, or history changed first |
| 5 | `recovery_required` | An interrupted or ambiguous step must be resolved with `recover` |
| 6 | `refused_guard` | Destructive command without `--confirm`, or a forbidden environment |
| 7 | `configuration` | Missing, ambiguous or invalid configuration, or a backend not compiled in |
| 8 | `read_refused` | A read-only command could not read without side effects; nothing was read or written |

Only codes 4 and 8 mean "nothing was written; running again is safe".
