CREATE TABLE update_channels (
    server_id TEXT PRIMARY KEY,
    channel_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    enabled BIGINT NOT NULL CHECK(enabled IN (0,1)),
    revision BIGINT NOT NULL DEFAULT 1,
    next_at BIGINT NOT NULL,
    lease_id TEXT,
    lease_until BIGINT,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL
);
CREATE INDEX update_channels_due ON update_channels(enabled, next_at, lease_until);

CREATE TABLE update_posts (
    server_id TEXT NOT NULL,
    tag TEXT NOT NULL,
    message_id TEXT,
    posted_at BIGINT NOT NULL,
    PRIMARY KEY (server_id, tag)
);

CREATE TABLE update_catalog (
    id BIGINT PRIMARY KEY CHECK(id = 1),
    etag TEXT,
    payload TEXT NOT NULL,
    fetched_at BIGINT NOT NULL
);
