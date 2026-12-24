-- migrater: depends_on = ["create_users"]
-- migrater: owns = ["index:users_email_idx"]
CREATE INDEX users_email_idx ON users (email);
