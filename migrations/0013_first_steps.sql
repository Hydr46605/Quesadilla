CREATE TABLE setup_checklists (
    server_id TEXT PRIMARY KEY NOT NULL,
    selection BIGINT NOT NULL CHECK (selection BETWEEN 0 AND 63),
    stage TEXT NOT NULL CHECK (stage IN ('choose','check','done')),
    revision BIGINT NOT NULL CHECK (revision > 0)
);

INSERT INTO setup_checklists (server_id, selection, stage, revision)
SELECT server_id, 0, 'done', 1 FROM (
    SELECT server_id FROM server_language
    UNION SELECT server_id FROM server_greetings
    UNION SELECT server_id FROM server_icons
    UNION SELECT server_id FROM role_settings
    UNION SELECT server_id FROM support_desks
    UNION SELECT server_id FROM ticket_settings
    UNION SELECT server_id FROM server_faq
    UNION SELECT server_id FROM server_backups
    UNION SELECT server_id FROM tickets
    UNION SELECT server_id FROM listening_preferences
    UNION SELECT server_id FROM moderation_actions
) AS configured;
