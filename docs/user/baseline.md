# Adopting an existing database

`cargo db baseline --version V --confirm` records every migration up to and including version `V` as applied, in batch 1, without running them. It refuses unless:

- history is empty (Migrater has never applied a migration to this database). A `migrate` that failed at its first statement, for example because the table exists, does not count, unless that statement may have done half of its work. If an earlier run stopped later than that, resolve it with [`recover`](recovery.md) first;
- every table, column, index and collection those migrations create exists, as `schema:inspect` sees it;
- every migration's effect can be checked: a raw SQL step must declare the objects it creates with `owns`.

Functions, policies, grants, roles, rows and objects in other schemas cannot be checked. If you know that the database matches such migrations, add `--accept-unverified`. It still refuses when raw SQL creates a table, schema or other object that is not there, so an empty or wrong database is not adopted by mistake. Migrater checks what it can, names the migrations it takes on your word, and records them. If your word is wrong, later migrations may fail, because Migrater believes those effects are there.

**In production**, name the database you mean: `cargo db baseline --version <last> --database shop --confirm`. The name must be the one the connection leads to (for SQLite, the file name), so a wrong address is refused. This works without `allow_destructive`, because a baseline drops nothing.

Data is never touched. After a baseline, later migrations apply normally, and the adopted objects become managed, so `migrate:fresh` may drop them.

Typical adoption of a database built by another tool: write migrations that describe the current schema, run `cargo db migrate:validate --offline`, then `cargo db baseline --version <last> --confirm`.
