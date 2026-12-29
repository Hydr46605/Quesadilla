-- SQLite cannot alter the original two-language CHECK in place.
CREATE TABLE server_language_next (
    server_id TEXT PRIMARY KEY NOT NULL,
    language TEXT NOT NULL CHECK (language IN ('en','it','es','ja','zh','hi','ru','uk'))
);
INSERT INTO server_language_next (server_id, language)
    SELECT server_id, language FROM server_language;
DROP TABLE server_language;
ALTER TABLE server_language_next RENAME TO server_language;
