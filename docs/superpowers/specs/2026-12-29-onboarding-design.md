# Server onboarding and repeat questions

Use Matador's existing roles instead of creating roles or synchronizing a
second member directory. The server owner with current role management
permission and Quesadilla configuration access reviews a role by name,
ID, permission flags and channel exceptions. Save either a join rule or
an optional role, never both. No retroactive bulk changes. Removing a rule
stops future grants without stripping existing roles.

The saved rule is the delegation. Gateway metadata can veto it, never
create it. A role with unknown, privileged or changed permissions cannot
be granted. Check the current member, role, server and requester again at
confirmation. Use native grants and revocations, not a replacement role
list. Exclude bots and ambiguous join events. Do not replay writes on
timeouts. Keep a bounded private result history per server, separate from
the public greeting and from moderation records. Do not store chat text.

Prefer a personal /roles picker to a public toggle for every role. A shared
panel can point to the personal picker without exposing member selections.
Give a clear empty state, show already held roles and explain failed writes.

Store a small searchable server FAQ. Admins preview additions and edits;
members read published answers privately. Reuse these answers as ticket
replies only after the assigned operator reviews the exact response. A
changed ticket, assignment, article or revoked grant invalidates the send.
Keep public knowledge separate from staff notes.

Validate each integration with synthetic gateway and HTTP fixtures,
including repeat joins, stale selections, missing masks, changed roles,
revocation, cross-server isolation and refused writes. Check both SQL
backends, restart and private packaging. Do not alter live settings.
