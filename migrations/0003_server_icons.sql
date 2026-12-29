CREATE TABLE server_icons (
    server_id TEXT NOT NULL,
    name TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('pending', 'added', 'refused')),
    PRIMARY KEY (server_id, name)
);
