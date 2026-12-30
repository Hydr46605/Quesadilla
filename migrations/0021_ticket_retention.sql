ALTER TABLE ticket_channels ADD COLUMN delete_after BIGINT;
ALTER TABLE ticket_channels ADD COLUMN cleanup_next BIGINT;
CREATE INDEX ticket_channel_expiry ON ticket_channels(cleanup_next, server_id, ticket_id) WHERE cleanup_next IS NOT NULL;
