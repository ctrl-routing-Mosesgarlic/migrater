# 0022. The marker scan allows one file name

Status: accepted. Date: 2026-12-25. Rule: R1.

## Context

The owner asked for a file whose name contains a word the marker scan bans. The ledger and the README have to link to it.

## Decision

`.config/forbid.toml` lists that one file name under `names`. The scan removes exactly that text from a line before looking for markers. No path is exempted: the file itself is scanned like any other, and a marker next to the name still fails.

## Consequences

The three governing documents and the scan's own configuration stay the only exempt paths.
