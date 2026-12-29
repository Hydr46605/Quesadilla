ALTER TABLE tickets ADD COLUMN category BIGINT NOT NULL DEFAULT 0;
ALTER TABLE tickets ADD COLUMN category_name TEXT NOT NULL DEFAULT '';
ALTER TABLE tickets ADD COLUMN priority BIGINT NOT NULL DEFAULT 0 CHECK (priority BETWEEN 0 AND 2);
ALTER TABLE tickets ADD COLUMN rating BIGINT CHECK (rating BETWEEN 1 AND 5);
ALTER TABLE tickets ADD COLUMN case_number BIGINT;
CREATE UNIQUE INDEX ticket_number ON tickets(server_id, case_number);
CREATE UNIQUE INDEX active_by_topic ON tickets(server_id, requester, category) WHERE closed = 0;
DROP INDEX one_active_ticket;

CREATE TABLE support_desks (
    server_id TEXT PRIMARY KEY NOT NULL,
    revision BIGINT NOT NULL,
    template TEXT NOT NULL
);
CREATE TABLE ticket_counters (
    server_id TEXT PRIMARY KEY NOT NULL,
    last_number BIGINT NOT NULL
);
CREATE TABLE ticket_notes (
    server_id TEXT NOT NULL,
    ticket_id TEXT NOT NULL,
    note_id TEXT NOT NULL,
    author TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    PRIMARY KEY(server_id, ticket_id, note_id),
    FOREIGN KEY(server_id, ticket_id) REFERENCES tickets(server_id, ticket_id)
);
CREATE TABLE ticket_alerts (
    server_id TEXT NOT NULL,
    person TEXT NOT NULL,
    last_sent BIGINT NOT NULL DEFAULT 0,
    enabled BIGINT NOT NULL CHECK (enabled IN (0, 1)),
    revision BIGINT NOT NULL,
    PRIMARY KEY(server_id, person)
);
