CREATE TABLE listening_preferences (
    server_id TEXT NOT NULL,
    person_id TEXT NOT NULL,
    username TEXT NOT NULL CHECK (length(username) BETWEEN 1 AND 32),
    revision TEXT NOT NULL,
    PRIMARY KEY (server_id, person_id)
);
