# Adopting an existing database

`cargo db baseline --version V --confirm` records every migration up to and including version `V` as applied, in batch 1, without running them. It refuses unless:

- history is empty (Migrater has never migrated this database);
- every table, column, index and collection those migrations create exists, as `schema:inspect` sees it;
- every migration's effect can be checked: a raw SQL step must declare the objects it creates with `owns`.

Data is never touched. After a baseline, later migrations apply normally, and the adopted objects become managed, so `migrate:fresh` may drop them.

Typical adoption of a database built by another tool: write migrations that describe the current schema, run `cargo db migrate:validate --offline`, then `cargo db baseline --version <last> --confirm`.
