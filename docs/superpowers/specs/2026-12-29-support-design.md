# Quesadilla 2.8: moderation and private support

Tools that need no saved settings work even without a configured database.
Use an explicit current permission mask for deletion, never a cached role.
Prove the latest numeric window with Matador's `after` cursor before
offering deletion. Only those IDs can be confirmed. Exclude pins before
display and check again before writing. Do not silently replace targets.

Use private, revocable warnings for initial manual moderation. Use Torero's
native filter policy for AutoMod, not a second message scanner. Only edit
recognized boolean fields after review. Re-read the policy, preserve unknown
fields and decline stale changes. No automatic bans or kicks.

Tickets use private interaction replies, not public threads or channel
creation followed by permission changes. One active ticket per requester
and server. Requester and authorized staff can read paginated transcripts.
Staff can claim and release ownership. Both sides can reply and close after
review. Reopening preserves the transcript. Versioned writes and a partial
unique index enforce concurrency across processes. Pausing intake never
blocks existing conversations. No private content in logs or notifications.

Validate with SQLite and PostgreSQL, mock HTTP and loopback gateway runs,
including unauthorized clicks, stale screens and mixed-server isolation.
Package locally; no production change during development.
