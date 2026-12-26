-- migrater: owns = ["table:notes"]
CREATE TABLE notes (id INT PRIMARY KEY, body VARCHAR(20));
INSERT INTO notes VALUES (1, 'é');
