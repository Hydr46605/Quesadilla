CREATE TABLE moderation_actions (
    server_id TEXT NOT NULL,
    action_id TEXT NOT NULL,
    actor TEXT NOT NULL,
    target TEXT NOT NULL,
    operation TEXT NOT NULL CHECK (operation IN ('kick','ban','unban')),
    reason TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    confirmed BIGINT NOT NULL DEFAULT 0 CHECK (confirmed IN (0,1)),
    PRIMARY KEY(server_id,action_id)
);
CREATE INDEX moderation_recent ON moderation_actions(server_id,created_at,action_id);
