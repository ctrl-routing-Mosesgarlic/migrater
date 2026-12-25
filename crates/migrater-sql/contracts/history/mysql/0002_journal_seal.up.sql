-- The journal is append-only without triggers, which an ordinary account may
-- not create while the binary log is on (error 1419, ADR 0023). `seal` is a
-- fingerprint of the whole row, and `_migrater_journal_seals` refers to it,
-- so InnoDB refuses to change or delete a sealed row.
ALTER TABLE _migrater_journal ADD COLUMN seal CHAR(64) CHARACTER SET ascii COLLATE ascii_bin
        GENERATED ALWAYS AS (SHA2(CONCAT_WS('|', run_id, project, version, direction, step, phase,
            COALESCE(result, ''), at, COALESCE(detail, '')), 256)) STORED NOT NULL,
    ADD UNIQUE KEY _migrater_journal_seal (id, seal);
CREATE TABLE _migrater_journal_seals (
    journal_id BIGINT PRIMARY KEY,
    seal CHAR(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
    FOREIGN KEY (journal_id, seal) REFERENCES _migrater_journal (id, seal)
        ON DELETE RESTRICT ON UPDATE RESTRICT
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
INSERT INTO _migrater_journal_seals (journal_id, seal)
    SELECT j.id, j.seal FROM _migrater_journal j
    LEFT JOIN _migrater_journal_seals s ON s.journal_id = j.id
    WHERE s.journal_id IS NULL;
DROP TRIGGER _migrater_journal_no_update;
DROP TRIGGER _migrater_journal_no_delete;
INSERT INTO _migrater_meta (internal_version) VALUES (2);
