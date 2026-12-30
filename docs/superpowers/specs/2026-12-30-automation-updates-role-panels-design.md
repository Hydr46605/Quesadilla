# Quesadilla 2.17: recurring posts, release updates and public role panels

Build three independent subsystems. They may share only proven safety
primitives: tenant-scoped persistence, revision checks, bounded workers,
leases, explicit timeouts and no blind retry after an uncertain write. Do not
create a generic automation framework. Do not push, tag, publish a release or
change the active listener while implementing this version.

## Recurring posts

Recurring posts are independent messages, not a strict round-robin sequence.
Each post belongs to one server and one text or announcement channel. The owner
configures title, body, optional picture and card color, mention target, an
interval in minutes from 30 to 10080, and whether the post is active. Mention
targets are none, one server role, `@here` or `@everyone`; arbitrary person
mentions are not offered. Mass mentions stay possible but require an explicit
warning and confirmation before publication. A post publishes a new channel
message every time; it never edits or reuses the previous occurrence.

Store a durable `next_at` deadline. One bounded worker scans due rows, takes a
short database lease, revalidates server, channel, permissions and revision,
then sends at most a bounded batch. If the bot was offline across several
deadlines it publishes once and schedules the next occurrence from the current
time. A confirmed HTTP success, even without a message receipt, completes the
occurrence because no later edit depends on the receipt. A definite refusal
pauses the post as blocked. A timeout, uncertain response, interrupted worker
or expired lease marks the occurrence uncertain instead of retrying blindly;
the owner reviews the channel and resumes or disables the post. This trades
automatic recovery for a hard no-duplicate guarantee.

Configuration lives in `/setup` under a new automation section and uses the
existing private navigation. Show a preview before saving. Limits are explicit
and reversible: at most 25 active posts per server and 10 per channel. Body,
title and labels use the same bounded lengths as announcements. Test rotation
independence, exact interval validation, missed-run recovery, pause and
resume, channel loss, permission drift, expired leases and ambiguous sends.

## Release update channel

The owner may choose one optional update channel per server. Release facts come
from live GitHub Releases for `Hydr46605/Quesadilla`; bundled changelog text is
never the production source. Fetch only stable, non-draft, non-prerelease tags
matching `v2.x.y`, using the public GitHub API over HTTPS, no redirect, a
Quesadilla user agent, a short timeout, a bounded response body and conditional
requests. Cache the release catalog durably so several servers do not cause
one GitHub request each. Refresh it at most once per hour per listener.

Each update message carries a plain marker line such as `Quesadilla v2.16.0`
plus a rich card and a link button to the GitHub Release. The marker is small
and factual; it is also the channel-local idempotency key. Formatting is
deterministic: release title and publication date first, Markdown headings
become compact sections, bullets are preserved in readable order, long sections
are split across at most a few cards, and oversized content links back to the
full release instead of truncating silently. The original English release text
is preserved; only presentation is adapted, not translated or rewritten.

On enable, startup and each sync deadline, inspect the channel itself before
deciding what is missing. Read at most two latest pages, parse update markers
written by Quesadilla, reconcile them into the database and publish missing
2.x releases oldest first. If the channel is empty or has no markers, backfill
the whole 2.x history. Publish one missing release per sync turn, seven minutes
apart. Do not flood the channel. A release already present in the channel is
never posted again, even if the local database lost its row. Deduplicate by
server and tag in the database as a second guard.

A confirmed send records the release tag. A missing receipt is still success
when the HTTP status confirms the write. An ambiguous or failed send pauses
that server's sync until the next scan; the marker scan can reconcile a write
that actually landed. Test marker parsing, empty channels, partially synced
channels, ordering, seven-minute spacing, GitHub 304/error/invalid payloads,
pagination bounds, deduplication after database loss and restart recovery.

## Public role panels

Role panels are persistent public messages. Multiple panels may exist in one
channel. Each panel has title, body, optional picture, optional card color,
custom item labels and one mode:

- toggle buttons: each button adds the role when absent or removes it when present;
- multi-select menu: submitting the menu makes the member's listed roles match the selected set;
- exclusive group: selecting one role removes the other roles in that panel.

An exclusive panel is one group. Owners can create separate panels for separate
groups rather than mixing several exclusive groups in one message. A panel can
offer up to 25 roles because that is Matador's component choice/button bound;
a server can have at most 50 panels. Labels stay within component limits.
Public clicks answer privately with exactly what changed or why nothing
changed. Do not force members through a confirmation step for normal use.

Owners may offer dangerous roles, including Administrator, when they explicitly
confirm the risk. The configuration review names administrative and moderation
powers and direct channel overwrites in plain language. Critical roles require
a second explicit confirmation. Quesadilla's own operational roles remain
unavailable: verification roles, ticket staff roles and roles already assigned
by automatic role rules are not self-service because the bot relies on their
lifecycle. `@everyone`, unknown roles, bot-managed integration roles and roles
the bot cannot structurally assign are also unavailable. Every click re-checks
the interaction server, channel and person, panel revision, role existence and
current membership. Assignment itself uses the existing transactional role
assignment evidence pattern; a lost or ambiguous role write is never blindly
retried.

Publication and edits are protected like other shared panels. Store panel
configuration durably before publishing, then store the message receipt. A
successful create without a receipt leaves the panel uncertain rather than
publishing a duplicate. Editing a panel increments its revision, revalidates
all roles and updates the existing message. Component IDs carry panel and
revision so stale clicks are recognized instead of applying an outdated role
set. Test toggle, multi-select and exclusive behavior, multiple panels in one
channel, stale revisions, cross-server isolation, dangerous-role review,
reserved-role exclusion, hierarchy/API refusal, lost receipts and restart.

## Integration and verification

Expose recurring posts, updates and role panels from `/setup` without adding
slash commands in this version. Reuse existing artwork only where it matches
the meaning; do not generate new artwork unless a screen otherwise becomes
misleading. All visible owner-facing text follows the eight-language catalog
rule. Update operator documentation and the changelog for 2.17.0.

Run deterministic SQLite tests first, then PostgreSQL where the feature uses
portable migrations. Verify component payloads with synthetic interactions and
loopback HTTP fixtures. Exercise desktop and mobile-width renderings where the
simulated client supports them. Finish with the full local gates: formatting,
Clippy, tests, build and audit. Keep all work local; no push, tag, GitHub
release, crates publication or live-instance cutover.
