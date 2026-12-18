CREATE TABLE _migrater_meta (
    internal_version INTEGER PRIMARY KEY,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE _migrater_history (
    project TEXT NOT NULL,
    version BIGINT NOT NULL CHECK (version BETWEEN 19700101000000 AND 99991231235959),
    name TEXT NOT NULL,
    checksum TEXT NOT NULL CHECK (length(checksum) = 74 AND checksum LIKE 'sha256:v1:%'),
    down_checksum TEXT NOT NULL CHECK (length(down_checksum) = 74 AND down_checksum LIKE 'sha256:v1:%'),
    batch BIGINT NOT NULL CHECK (batch > 0),
    ordinal BIGINT NOT NULL CHECK (ordinal > 0),
    applied_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    duration_ms BIGINT NOT NULL CHECK (duration_ms >= 0),
    run_id TEXT NOT NULL,
    tool_version TEXT NOT NULL,
    PRIMARY KEY (project, version),
    UNIQUE (project, name),
    UNIQUE (project, ordinal)
);
CREATE TABLE _migrater_journal (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    run_id TEXT NOT NULL,
    project TEXT NOT NULL,
    version BIGINT NOT NULL,
    direction TEXT NOT NULL CHECK (direction IN ('up','down','recover','baseline','fresh','seed')),
    step INTEGER NOT NULL CHECK (step > 0),
    phase TEXT NOT NULL CHECK (phase IN ('intent','outcome')),
    result TEXT,
    at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    detail TEXT,
    CHECK ((phase = 'intent' AND result IS NULL) OR
           (phase = 'outcome' AND result IS NOT NULL AND result IN ('ok','failed','ambiguous'))),
    UNIQUE (project, run_id, version, direction, step, phase)
);
CREATE FUNCTION _migrater_journal_append_only() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'journal is append-only';
END;
$$;
CREATE TRIGGER _migrater_journal_no_change BEFORE UPDATE OR DELETE ON _migrater_journal
    FOR EACH ROW EXECUTE FUNCTION _migrater_journal_append_only();
CREATE TABLE _migrater_objects (
    project TEXT NOT NULL,
    kind TEXT NOT NULL,
    schema_name TEXT NOT NULL,
    object_name TEXT NOT NULL,
    created_by_version BIGINT NOT NULL,
    PRIMARY KEY (kind, schema_name, object_name),
    FOREIGN KEY (project, created_by_version) REFERENCES _migrater_history (project, version)
);
CREATE TABLE _migrater_seeds (
    project TEXT NOT NULL,
    name TEXT NOT NULL,
    checksum TEXT NOT NULL,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    run_count BIGINT NOT NULL CHECK (run_count > 0),
    PRIMARY KEY (project, name)
);
CREATE TABLE _migrater_lock (
    project TEXT PRIMARY KEY,
    owner TEXT NOT NULL,
    token BIGINT NOT NULL CHECK (token > 0),
    expires_at TIMESTAMPTZ NOT NULL
);
INSERT INTO _migrater_meta (internal_version) VALUES (1);
