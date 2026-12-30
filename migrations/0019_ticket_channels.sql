CREATE TABLE ticket_channels (
    server_id TEXT NOT NULL,
    ticket_id TEXT NOT NULL,
    requester TEXT NOT NULL,
    case_number BIGINT NOT NULL,
    subject TEXT NOT NULL,
    body TEXT NOT NULL,
    topic TEXT NOT NULL,
    settings TEXT NOT NULL,
    staff_role TEXT NOT NULL,
    channel_id TEXT,
    panel_id TEXT,
    assigned TEXT,
    state TEXT NOT NULL CHECK(state IN ('creating','open','closed','archived','removed','uncertain')),
    pending TEXT,
    reason TEXT,
    revision BIGINT NOT NULL DEFAULT 1,
    updated_at BIGINT NOT NULL,
    PRIMARY KEY(server_id, ticket_id),
    UNIQUE(server_id, case_number),
    UNIQUE(server_id, channel_id)
);
CREATE UNIQUE INDEX one_active_channel ON ticket_channels(server_id, requester)
    WHERE state IN ('creating','open','uncertain') OR pending='reopen';
CREATE INDEX ticket_channel_staff ON ticket_channels(server_id, staff_role);
CREATE INDEX ticket_channel_queue ON ticket_channels(server_id, state, updated_at, ticket_id);

ALTER TABLE ticket_channels ADD COLUMN priority BIGINT NOT NULL DEFAULT 0;
ALTER TABLE ticket_channels ADD COLUMN archive_channel TEXT;
ALTER TABLE ticket_channels ADD COLUMN transcript TEXT;
ALTER TABLE ticket_channels ADD COLUMN exported TEXT;
ALTER TABLE ticket_channels ADD COLUMN export_destination TEXT;

CREATE TABLE ticket_channel_notes (
    server_id TEXT NOT NULL,
    ticket_id TEXT NOT NULL,
    note_id TEXT NOT NULL,
    author TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (server_id, ticket_id, note_id)
);

CREATE TABLE ticket_channel_guests (
    server_id TEXT NOT NULL,
    ticket_id TEXT NOT NULL,
    person TEXT NOT NULL,
    added_by TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (server_id, ticket_id, person)
);
