# 0005. 14-digit UTC versions stored as 64-bit integers

Status: accepted. Date: 2026-12-18. Rules: D19.

## Context

A 12-digit value such as `202612170001` sorts before every 14-digit timestamp, so a new migration would run as the oldest. `i32` overflows a 14-digit value.

## Decision

`Version` accepts only real `YYYYMMDDHHMMSS` UTC times (leap days checked), held as `u64` and stored as a 64-bit signed integer with a `CHECK` between 19700101000000 and 99991231235959. Generators use the current UTC second and bump one second past any collision. The derive and attribute macros reject 12-digit values at compile time.

## Consequences

Numeric, lexical and chronological order agree everywhere: in files, history and output.
