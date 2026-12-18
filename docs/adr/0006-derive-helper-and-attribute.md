# 0006. Derive helper and attribute share the name `migration`; the prelude omits the attribute

Status: accepted. Date: 2026-12-18. Rules: M2, M3.

## Context

With `#[migration(...)]` written above `#[derive(Migration)]` and the attribute macro also in scope, rustc reports E0659 plus the deny-by-default `legacy_derive_helpers` lint (reproduced on Rust 1.97 by the reference slice).

## Decision

The prelude exports the derive and `schema!`, never the attribute. The attribute is always written by path, `#[migrater::migration(...)]`. Both forms share one parser and one expansion function. A trybuild case pins the ordering error.

## Consequences

Users write the derive first and its helper second, as every example does.
