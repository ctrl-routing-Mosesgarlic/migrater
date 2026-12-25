DROP TABLE _migrater_journal_seals;
ALTER TABLE _migrater_journal DROP KEY _migrater_journal_seal, DROP COLUMN seal;
DELETE FROM _migrater_meta WHERE internal_version = 2;
