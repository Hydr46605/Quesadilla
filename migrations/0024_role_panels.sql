CREATE TABLE role_panels (
    server_id TEXT NOT NULL,
    panel_id TEXT NOT NULL,
    channel_id TEXT NOT NULL,
    message_id TEXT,
    owner_id TEXT NOT NULL,
    mode TEXT NOT NULL CHECK(mode IN ('toggle','select','exclusive')),
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    picture TEXT,
    color TEXT,
    state TEXT NOT NULL CHECK(state IN ('active','paused','uncertain','removed')),
    revision BIGINT NOT NULL DEFAULT 1,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    PRIMARY KEY (server_id, panel_id)
);
CREATE INDEX role_panels_channel ON role_panels(server_id, channel_id);

CREATE TABLE role_panel_items (
    server_id TEXT NOT NULL,
    panel_id TEXT NOT NULL,
    role_id TEXT NOT NULL,
    label TEXT NOT NULL,
    risk TEXT NOT NULL,
    position BIGINT NOT NULL,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (server_id, panel_id, role_id)
);
CREATE INDEX role_panel_items_panel ON role_panel_items(server_id, panel_id, position);
