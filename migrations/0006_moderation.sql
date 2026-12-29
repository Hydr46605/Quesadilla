CREATE TABLE server_warnings (
    server_id TEXT NOT NULL,
    warning_id TEXT NOT NULL,
    member_id TEXT NOT NULL,
    moderator_id TEXT NOT NULL,
    reason TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    revoked_by TEXT,
    revoked_at BIGINT,
    PRIMARY KEY (server_id, warning_id)
);
CREATE INDEX warnings_by_member ON server_warnings (server_id, member_id, created_at, warning_id);
