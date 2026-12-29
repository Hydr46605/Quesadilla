CREATE TABLE role_settings (
    server_id TEXT PRIMARY KEY,
    rules TEXT NOT NULL,
    revision BIGINT NOT NULL,
    last_event BIGINT NOT NULL DEFAULT 0
);

CREATE TABLE role_events (
    server_id TEXT NOT NULL,
    sequence BIGINT NOT NULL,
    person TEXT NOT NULL,
    label TEXT NOT NULL,
    action TEXT NOT NULL,
    outcome TEXT NOT NULL,
    happened BIGINT NOT NULL,
    PRIMARY KEY (server_id, sequence)
);

CREATE TABLE server_faq (
    server_id TEXT NOT NULL,
    article TEXT NOT NULL,
    title TEXT NOT NULL,
    answer TEXT NOT NULL,
    revision BIGINT NOT NULL,
    published BIGINT NOT NULL CHECK (published IN (0,1)),
    PRIMARY KEY (server_id, article)
);

CREATE TABLE server_backups (
    server_id TEXT NOT NULL,
    snapshot_id TEXT NOT NULL,
    created BIGINT NOT NULL,
    layout TEXT NOT NULL,
    PRIMARY KEY (server_id, snapshot_id)
);

CREATE TABLE layout_creations (
    server_id TEXT NOT NULL,
    resource TEXT NOT NULL,
    attempt TEXT NOT NULL,
    created_id TEXT,
    PRIMARY KEY (server_id, resource)
);
