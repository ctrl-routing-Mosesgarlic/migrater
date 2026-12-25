# MongoDB

Supported: MongoDB 8, as a replica set or a standalone server (CI runs 8.0; locally verified on 8.3.13). Older versions have not been tested.

- **Lease, not lock:** one document per project in `_migrater_lock` with an owner, a fencing token that changes with every new owner, and an expiry computed from the server clock. Every journal and history write checks the token first; a run that lost its lease stops before its next step.
- **Every step is journaled and idempotent:** before creating a collection or index Migrater checks whether it exists, so a step interrupted by a crash or a takeover can be resumed safely.
- **Transactions** are used only on replica sets, and only for Migrater's own rows.
- **Operations:** `create_collection` (with a validator), `drop_collection`, `rename_collection`, `create_document_index`, `drop_document_index`, `set_validator`, `update_documents`. SQL operations are refused at validation, naming the backend.
- The URL must name the database: `mongodb://host:27017/app`.
