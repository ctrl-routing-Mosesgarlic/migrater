# 0013. Configuration pipeline in core, not in the CLI

Status: accepted. Date: 2026-12-18. Rules: C5, R10.

## Decision

Discovery (`--config`, `MIGRATER_CONFIG`, parent walk), precedence (flags > `MIGRATER_*` > file > defaults), relative-path anchoring at the config file's directory and validation of every connection live once, in `migrater-core::config`, producing an immutable `ResolvedConfig` shared as `Arc`. The CLI only maps its arguments onto `Overrides`; an embedded application calls the same pipeline. Connection URLs are read by reference (`url_env`, `url_file`) only when a connection opens, and are wrapped in `Secret`.
