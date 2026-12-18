# 0010. SQLite reads by header and sidecars; refuse rather than create files

Status: accepted. Date: 2026-12-18. Rules: D1, D20.

## Context

A read-only open of a WAL database creates `-wal` and `-shm` files; an `immutable` open creates nothing but misses committed changes still in the `-wal` file. Both were reproduced on SQLite 3.53.1.

## Decision

Before opening, read byte 18 of the header and check the sidecars. Rollback-journal mode without a journal: read-only open. WAL with both sidecars: read-only open through them. WAL with neither: `immutable` open, then prove the main file's size and modification time unchanged and no `-wal` created; retry once, then refuse. Anything else: refuse with exit 8 (`ReadRefused`). Implemented in `migrater-sql/src/sqlite/read.rs` and used for history, inventory and schema reads.

## Sources

- https://www.sqlite.org/wal.html, https://www.sqlite.org/uri.html, https://www.sqlite.org/fileformat2.html (2026-12-18)
