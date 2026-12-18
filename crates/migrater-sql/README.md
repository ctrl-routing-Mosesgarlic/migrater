# migrater-sql

SQL drivers for [Migrater](../../README.md), one per feature: `sqlite`, `postgres`, `mysql`. Each implements the core driver traits with its own lock (SQLite lease, PostgreSQL polled advisory lock, MySQL polled `GET_LOCK`), its own DDL renderer, schema inspection, and the bookkeeping tables from `contracts/history/<backend>/`. SQLx provides connections and queries only.
