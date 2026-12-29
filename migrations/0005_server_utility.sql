CREATE TABLE server_utility (
    server_id TEXT PRIMARY KEY NOT NULL,
    clear_enabled BIGINT NOT NULL CHECK (clear_enabled IN (0, 1)),
    revision BIGINT NOT NULL CHECK (revision > 0)
);
