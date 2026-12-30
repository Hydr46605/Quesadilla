CREATE TABLE recurring_posts (
    server_id TEXT NOT NULL,
    post_id TEXT NOT NULL,
    channel_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    picture TEXT,
    color TEXT,
    mention TEXT NOT NULL,
    mention_role TEXT,
    interval_seconds BIGINT NOT NULL CHECK(interval_seconds BETWEEN 1800 AND 604800),
    state TEXT NOT NULL CHECK(state IN ('active','paused','blocked','uncertain')),
    next_at BIGINT NOT NULL,
    lease_id TEXT,
    lease_until BIGINT,
    last_posted_at BIGINT,
    last_message_id TEXT,
    revision BIGINT NOT NULL DEFAULT 1,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    PRIMARY KEY (server_id, post_id)
);
CREATE INDEX recurring_posts_due ON recurring_posts(state, next_at, lease_until);
CREATE INDEX recurring_posts_channel ON recurring_posts(server_id, channel_id);
