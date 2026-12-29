CREATE TABLE server_language (
    server_id TEXT PRIMARY KEY NOT NULL,
    language TEXT NOT NULL CHECK (language IN ('en', 'it'))
);
