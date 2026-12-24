-- migrater: depends_on = ["create_users"]
-- migrater: owns = ["index:users_active_idx"]
CREATE INDEX users_active_idx ON users (active);
