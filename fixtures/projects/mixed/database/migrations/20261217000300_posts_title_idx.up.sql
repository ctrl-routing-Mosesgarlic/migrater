-- migrater: depends_on = ["create_posts"]
CREATE INDEX posts_title_idx ON posts (title);
