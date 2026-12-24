-- migrater: irreversible = "the audit trail is kept forever"
CREATE TABLE audit (id INTEGER PRIMARY KEY, note TEXT);
