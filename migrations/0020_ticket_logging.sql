ALTER TABLE log_channels ADD COLUMN ticket_events BIGINT NOT NULL DEFAULT 0 CHECK (ticket_events IN (0,1));
