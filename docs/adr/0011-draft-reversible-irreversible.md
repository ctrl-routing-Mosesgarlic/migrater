# 0011. Draft, reversible and irreversible states; generators write drafts

Status: accepted. Date: 2026-12-18. Rules: R1.

## Decision

Every migration is a draft (`draft = true`; never planned), reversible (non-empty up and down) or irreversible (non-empty up, empty down, `irreversible = "reason"`). `make:migration` and `make:seeder` always write drafts. `migrate` refuses drafts with exit 3, naming each; `migrate:validate` and `migrate:status` list them as warnings; a finished migration that depends on a draft is an error. The migration-file and seeder-file contracts express the three states.
