# 0019. Acquire the MongoDB lease in two atomic steps

Status: accepted. Date: 2026-12-18. Rules: D15 (amended).

## Context

D15 specified one `findOneAndUpdate` with `upsert: true` whose filter tests expiry with `{ $expr: { $lt: ["$expires_at", "$$NOW"] } }`, and called the protocol a design until item 21 proved it on a real server. The item 21 suite (`crates/migrater-testkit/tests/services.rs`) ran it against MongoDB 8.3.13 and the server refused it: `$expr is not allowed in the query predicate for an upsert` (code 224, `QueryFeatureNotAllowed`). Observed behaviour wins over the design (master prompt §2).

## Options

- Compare `expires_at` with the client's clock: breaks "always computed from the server clock".
- Two atomic single-document operations, each one the server accepts.

## Decision

1. Renew or take over: `findOneAndUpdate` with the D15 filter (`owner` is me, or `$expr` says expired) and the D15 pipeline, without upsert. The token increments on every change of owner.
2. If nothing matched, create: `findOneAndUpdate` with filter `{ _id: <project>, owner: { $exists: false } }`, a pipeline that sets `owner`, `token = 1` and `expires_at = $$NOW + lease`, and `upsert: true`. When a lease document exists, the filter does not match, the upsert inserts the same `_id`, and the duplicate-key error (11000) means another run holds the lease: poll until `lock_wait`, then exit 4.

Both use write concern `majority`. Fencing, renewal and release are unchanged: every journal and history write checks that the lease still holds this run's owner and token.

## Consequences

D15 in the build rules and guide §9.4 describe the two steps. The suite proves acquisition, takeover of an expired lease (token 5 → 6), contention on a live lease (exit 4) and release, on a replica set and on a standalone server.

## Sources

- Reproduction: `cargo test -p migrater-testkit --test services -- mongodb` against `mongod` 8.3.13 started by `cargo xtask services up` (2026-12-18).
- https://www.mongodb.com/docs/manual/reference/operator/query/expr/ (2026-12-18)
