CREATE TABLE log_channels (
    server_id TEXT NOT NULL,
    channel_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    events BIGINT NOT NULL CHECK (events BETWEEN 0 AND 8191),
    revision BIGINT NOT NULL CHECK (revision > 0),
    changed_at BIGINT NOT NULL,
    PRIMARY KEY (server_id, channel_id)
);

ALTER TABLE verification_roles ADD COLUMN panel_channel TEXT;
