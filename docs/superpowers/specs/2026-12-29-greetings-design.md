# Quesadilla 2.1.0: server settings and greetings

Use one optional `/config` panel, not separate commands per event. An operator
assigns administrators explicitly per server. Each panel is private and bound
to a server, person, channel and expiring interaction. Neither cached roles
nor command visibility authorize changes. Announcement publishers remain a
separate policy. An installation without administrators needs no database.

Welcome and Goodbye are independent, initially off. Open the panel in the
destination channel, choose a greeting and inspect the private preview. Edit
the title and body, change the presentation or keep the preset. Only explicit
confirmation saves and activates the greeting here. Pausing preserves the
template. Reject stale edits and do not silently move active greetings.

Use the existing folded Q mark, high-contrast black and white artwork and one
directional accent per event. Keep meaning in native card text, not the image.
Place short native actions below the card. Use the same renderer for previews
and delivery. Do not invent account names, permissions or latency figures.

Persist settings by server and event with SQLx migrations for SQLite and
PostgreSQL. Use optimistic revisions, bounded queues and one active listener
per shard. Only actual member events can trigger sends. READY, updates,
unconfigured servers and repeated events must not generate extra messages.
Bound duplicate suppression, report delivery problems, and never retry an
ambiguous POST. Avoid collecting a membership history.

Verify tenant isolation, permissions, expired panels, competing saves,
persistence across restarts, event filtering, duplicate suppression, failures
and reconnects with synthetic data. Review the artwork and private/public
states locally. Distinguish local verification from real Matador rendering.
