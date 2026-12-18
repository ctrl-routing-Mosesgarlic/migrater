# 0003. Own exhaustive DDL renderer; no SeaQuery for DDL

Status: accepted. Date: 2026-12-18. Rules: R4, M10.

## Context

SeaQuery 1.0.2 panics on several SQLite `ALTER TABLE` forms (multi-option alter, modify column, add or drop foreign key, drop constraint). Checksums must not depend on rendered SQL (M10), so a renderer upgrade must never change identity.

## Decision

`migrater-sql/src/render` holds one `Dialect` trait and one implementation per backend. Each returns `Result`: an operation a backend cannot express is an error naming the backend, never a panic. SQLite routes changes `ALTER TABLE` cannot make through the D5 rebuild. Checksums hash canonical `Operation` bytes from `migrater-schema::Encoder`.

## Consequences

New `Operation` variants do not compile until the encoder decides their bytes; renderers handle the `#[non_exhaustive]` wildcard with an error.

## Sources

- https://docs.rs/sea-query/1.0.2/src/sea_query/backend/sqlite/table.rs.html (2026-12-18)
