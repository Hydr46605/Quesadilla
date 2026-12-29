CREATE TABLE server_greetings (
    server_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('welcome', 'goodbye')),
    channel_id TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    theme TEXT NOT NULL CHECK (theme IN ('signature', 'mono', 'plain')),
    enabled BIGINT NOT NULL CHECK (enabled IN (0, 1)),
    revision BIGINT NOT NULL CHECK (revision > 0),
    PRIMARY KEY (server_id, kind)
);
