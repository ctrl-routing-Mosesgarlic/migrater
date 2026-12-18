CREATE TABLE _migrater_meta (
    internal_version INT PRIMARY KEY,
    applied_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
CREATE TABLE _migrater_history (
    project VARCHAR(63) NOT NULL,
    version BIGINT NOT NULL CHECK (version BETWEEN 19700101000000 AND 99991231235959),
    name VARCHAR(63) NOT NULL,
    checksum CHAR(74) NOT NULL CHECK (checksum LIKE 'sha256:v1:%'),
    down_checksum CHAR(74) NOT NULL CHECK (down_checksum LIKE 'sha256:v1:%'),
    batch BIGINT NOT NULL CHECK (batch > 0),
    ordinal BIGINT NOT NULL CHECK (ordinal > 0),
    applied_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    duration_ms BIGINT NOT NULL CHECK (duration_ms >= 0),
    run_id VARCHAR(64) NOT NULL,
    tool_version VARCHAR(32) NOT NULL,
    PRIMARY KEY (project, version),
    UNIQUE (project, name),
    UNIQUE (project, ordinal)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
CREATE TABLE _migrater_journal (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    run_id VARCHAR(64) NOT NULL,
    project VARCHAR(63) NOT NULL,
    version BIGINT NOT NULL,
    direction VARCHAR(16) NOT NULL CHECK (direction IN ('up','down','recover','baseline','fresh','seed')),
    step INT NOT NULL CHECK (step > 0),
    phase VARCHAR(16) NOT NULL CHECK (phase IN ('intent','outcome')),
    result VARCHAR(16),
    at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    detail TEXT,
    CHECK ((phase = 'intent' AND result IS NULL) OR
           (phase = 'outcome' AND result IS NOT NULL AND result IN ('ok','failed','ambiguous'))),
    UNIQUE (project, run_id, version, direction, step, phase)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
CREATE TRIGGER _migrater_journal_no_update BEFORE UPDATE ON _migrater_journal
    FOR EACH ROW SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = 'journal is append-only';
CREATE TRIGGER _migrater_journal_no_delete BEFORE DELETE ON _migrater_journal
    FOR EACH ROW SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = 'journal is append-only';
CREATE TABLE _migrater_objects (
    project VARCHAR(63) NOT NULL,
    kind VARCHAR(16) NOT NULL,
    schema_name VARCHAR(63) NOT NULL,
    object_name VARCHAR(63) NOT NULL,
    created_by_version BIGINT NOT NULL,
    PRIMARY KEY (kind, schema_name, object_name),
    FOREIGN KEY (project, created_by_version) REFERENCES _migrater_history (project, version)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
CREATE TABLE _migrater_seeds (
    project VARCHAR(63) NOT NULL,
    name VARCHAR(63) NOT NULL,
    checksum CHAR(74) NOT NULL,
    applied_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    run_count BIGINT NOT NULL CHECK (run_count > 0),
    PRIMARY KEY (project, name)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
CREATE TABLE _migrater_lock (
    project VARCHAR(63) PRIMARY KEY,
    owner VARCHAR(64) NOT NULL,
    token BIGINT NOT NULL CHECK (token > 0),
    expires_at DATETIME(6) NOT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
INSERT INTO _migrater_meta (internal_version) VALUES (1);
