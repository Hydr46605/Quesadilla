CREATE TABLE guard_graphs (
    server_id TEXT PRIMARY KEY NOT NULL,
    owner_id TEXT NOT NULL,
    revision BIGINT NOT NULL,
    grants_json TEXT NOT NULL
);

CREATE TABLE guard_log (
    server_id TEXT NOT NULL,
    event_id TEXT NOT NULL,
    actor TEXT NOT NULL,
    operation TEXT NOT NULL,
    target TEXT NOT NULL,
    reason TEXT NOT NULL,
    outcome TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (server_id, event_id, target)
);
CREATE INDEX guard_recent ON guard_log(server_id, created_at, event_id);

CREATE TABLE raid_policy (
    server_id TEXT PRIMARY KEY NOT NULL,
    threshold BIGINT NOT NULL CHECK (threshold IN (0,5,10,20)),
    until_time BIGINT NOT NULL DEFAULT 0,
    revision BIGINT NOT NULL
);
CREATE TABLE raid_joins (
    server_id TEXT NOT NULL,
    person TEXT NOT NULL,
    seen BIGINT NOT NULL,
    PRIMARY KEY (server_id, person)
);
CREATE INDEX raid_window ON raid_joins(server_id,seen);

CREATE TABLE guard_locks (
    server_id TEXT PRIMARY KEY NOT NULL,
    role_id TEXT NOT NULL,
    original TEXT NOT NULL,
    restricted TEXT NOT NULL,
    phase TEXT NOT NULL,
    event_id TEXT NOT NULL
);
