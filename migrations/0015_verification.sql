CREATE TABLE verification_roles (
    server_id TEXT PRIMARY KEY NOT NULL,
    owner_id TEXT NOT NULL,
    role_id TEXT,
    role_name TEXT NOT NULL,
    revision BIGINT NOT NULL
);
