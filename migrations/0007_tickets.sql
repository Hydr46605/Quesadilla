CREATE TABLE ticket_settings (
    server_id TEXT PRIMARY KEY NOT NULL,
    accepting BIGINT NOT NULL CHECK (accepting IN (0, 1)),
    revision BIGINT NOT NULL CHECK (revision > 0)
);

CREATE TABLE tickets (
    server_id TEXT NOT NULL,
    ticket_id TEXT NOT NULL,
    requester TEXT NOT NULL,
    subject TEXT NOT NULL,
    assigned TEXT,
    closed BIGINT NOT NULL DEFAULT 0 CHECK (closed IN (0, 1)),
    waiting_staff BIGINT NOT NULL DEFAULT 1 CHECK (waiting_staff IN (0, 1)),
    updated_at BIGINT NOT NULL,
    revision BIGINT NOT NULL DEFAULT 1,
    PRIMARY KEY (server_id, ticket_id)
);
CREATE UNIQUE INDEX one_active_ticket ON tickets(server_id, requester) WHERE closed = 0;
CREATE INDEX ticket_queue ON tickets(server_id, closed, updated_at, ticket_id);
CREATE INDEX ticket_history ON tickets(server_id, requester, closed, updated_at, ticket_id);

CREATE TABLE ticket_entries (
    server_id TEXT NOT NULL,
    ticket_id TEXT NOT NULL,
    revision BIGINT NOT NULL,
    actor TEXT NOT NULL,
    event TEXT NOT NULL CHECK (event IN ('message','claim','release','close','reopen')),
    body TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (server_id, ticket_id, revision),
    FOREIGN KEY (server_id, ticket_id) REFERENCES tickets(server_id, ticket_id)
);
