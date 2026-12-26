PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE _migrater_meta (
    internal_version INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
) STRICT;
INSERT INTO _migrater_meta VALUES(1,'2026-12-26 18:47:57');
CREATE TABLE _migrater_history (
    project TEXT NOT NULL,
    version INTEGER NOT NULL CHECK (version BETWEEN 19700101000000 AND 99991231235959),
    name TEXT NOT NULL,
    checksum TEXT NOT NULL CHECK (length(checksum)=74 AND checksum LIKE 'sha256:v1:%'),
    down_checksum TEXT NOT NULL CHECK (length(down_checksum)=74 AND down_checksum LIKE 'sha256:v1:%'),
    batch INTEGER NOT NULL CHECK (batch > 0),
    ordinal INTEGER NOT NULL CHECK (ordinal > 0),
    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    duration_ms INTEGER NOT NULL CHECK (duration_ms >= 0),
    run_id TEXT NOT NULL,
    tool_version TEXT NOT NULL,
    PRIMARY KEY (project, version),
    UNIQUE (project, name),
    UNIQUE (project, ordinal)
) STRICT;
INSERT INTO _migrater_history VALUES('upgrade',20260101000100,'users','sha256:v1:87acad5cfcf33639e02b54dd12299e3ea833abe8f1f98faf2023a14316beb368','sha256:v1:ee0a6e51e1cdadaeac8e0d041638230b22e0b34914115e28c1112a3e309e10d5',1,1,'2026-12-26 18:47:57',18,'01a2b3ae5965-000aba8e-00000003','0.1.0');
INSERT INTO _migrater_history VALUES('upgrade',20260101000200,'notes','sha256:v1:8adc22450d73f6ab70eb1f3be0e9e1b26e3d7bf0408294460e29a5c01bff20bf','sha256:v1:0fd26d7ac8fa0ee4523b6e997f58569ebef1de98df9a9ac500b78265dd43c0a1',1,2,'2026-12-26 18:47:57',35,'01a2b3ae5965-000aba8e-00000003','0.1.0');
INSERT INTO _migrater_history VALUES('upgrade',20260101000300,'wider','sha256:v1:032c5cc97e903224949c3816a8cb356590dbf6ec5f966f2824c382eb0fc3c0ed','sha256:v1:83f1e7ec75a09f54283765350333fb7b05ec59b0498a3faf0d0e71812c33da42',2,3,'2026-12-26 18:47:57',26,'01a2b3ae5aae-000abaab-00000003','0.1.0');
CREATE TABLE _migrater_journal (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id TEXT NOT NULL,
    project TEXT NOT NULL,
    version INTEGER NOT NULL,
    direction TEXT NOT NULL CHECK (direction IN ('up','down','recover','baseline','fresh','seed')),
    step INTEGER NOT NULL CHECK (step > 0),
    phase TEXT NOT NULL CHECK (phase IN ('intent','outcome')),
    result TEXT,
    at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    detail TEXT,
    CHECK ((phase='intent' AND result IS NULL) OR
           (phase='outcome' AND result IS NOT NULL AND result IN ('ok','failed','ambiguous'))),
    UNIQUE (project, run_id, version, direction, step, phase)
) STRICT;
INSERT INTO _migrater_journal VALUES(1,'01a2b3ae5965-000aba8e-00000003','upgrade',20260101000100,'up',1,'intent',NULL,'2026-12-26T18:47:57.698Z','transaction');
INSERT INTO _migrater_journal VALUES(2,'01a2b3ae5965-000aba8e-00000003','upgrade',20260101000100,'up',1,'outcome','ok','2026-12-26T18:47:57.716Z','transaction');
INSERT INTO _migrater_journal VALUES(3,'01a2b3ae5965-000aba8e-00000003','upgrade',20260101000200,'up',1,'intent',NULL,'2026-12-26T18:47:57.716Z','transaction');
INSERT INTO _migrater_journal VALUES(4,'01a2b3ae5965-000aba8e-00000003','upgrade',20260101000200,'up',1,'outcome','ok','2026-12-26T18:47:57.752Z','transaction');
INSERT INTO _migrater_journal VALUES(5,'01a2b3ae5aae-000abaab-00000003','upgrade',20260101000300,'up',1,'intent',NULL,'2026-12-26T18:47:57.930Z','transaction');
INSERT INTO _migrater_journal VALUES(6,'01a2b3ae5aae-000abaab-00000003','upgrade',20260101000300,'up',1,'outcome','ok','2026-12-26T18:47:57.958Z','transaction');
CREATE TABLE _migrater_objects (
    project TEXT NOT NULL,
    kind TEXT NOT NULL,
    schema_name TEXT NOT NULL,
    object_name TEXT NOT NULL,
    created_by_version INTEGER NOT NULL,
    PRIMARY KEY (kind, schema_name, object_name),
    FOREIGN KEY (project, created_by_version) REFERENCES _migrater_history(project, version)
) STRICT;
INSERT INTO _migrater_objects VALUES('upgrade','table','main','users',20260101000100);
INSERT INTO _migrater_objects VALUES('upgrade','table','main','notes',20260101000200);
CREATE TABLE _migrater_seeds (
    project TEXT NOT NULL,
    name TEXT NOT NULL,
    checksum TEXT NOT NULL,
    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    run_count INTEGER NOT NULL CHECK (run_count > 0),
    PRIMARY KEY (project, name)
) STRICT;
CREATE TABLE _migrater_lock (
    project TEXT PRIMARY KEY,
    owner TEXT NOT NULL,
    token INTEGER NOT NULL CHECK (token > 0),
    expires_at TEXT NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS "users" (
  "id" INTEGER PRIMARY KEY AUTOINCREMENT,
  "email" TEXT CHECK (length("email") <= 80) NOT NULL UNIQUE
, "phone" TEXT CHECK (length("phone") <= 20));
CREATE TABLE notes (id INT PRIMARY KEY, body VARCHAR(20));
INSERT INTO notes VALUES(1,'é');
PRAGMA writable_schema=ON;
CREATE TABLE IF NOT EXISTS sqlite_sequence(name,seq);
DELETE FROM sqlite_sequence;
INSERT INTO sqlite_sequence VALUES('_migrater_journal',6);
CREATE TRIGGER _migrater_journal_update BEFORE UPDATE ON _migrater_journal
BEGIN SELECT RAISE(ABORT, 'journal is append-only'); END;
CREATE TRIGGER _migrater_journal_delete BEFORE DELETE ON _migrater_journal
BEGIN SELECT RAISE(ABORT, 'journal is append-only'); END;
PRAGMA writable_schema=OFF;
COMMIT;
