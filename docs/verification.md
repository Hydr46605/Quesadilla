# Verifying a Matador installation

Run the [local checks](../README.md#verification) first. Use a dedicated bot and disposable servers for tests that register commands or post messages.

## 2.17.0 automation, updates and role panels

- Run `cargo test --locked recurring` for interval validation, one-message
  recurrence, missed-run recovery, lease expiry, API refusal, ambiguous
  sends and the owner wizard.
- Run `cargo test --locked updates` for GitHub release filtering, exact
  bot-authored markers, empty-channel backfill, oldest-first ordering,
  seven-minute spacing, marker reconciliation and the owner panel.
- Run `cargo test --locked panel_tests` for toggle, multi-select and
  exclusive role semantics, multiple panels in one channel, cross-server
  isolation, stale revisions, critical-role double confirmation,
  reserved-role exclusion, hierarchy and permission drift, API refusal,
  restart independence, lost receipts and duplicate prevention.
- Migrations 0022, 0023 and 0024 add new tenant-scoped tables only.
  Rehearse them on a database copy before production. PostgreSQL and
  SQLite use the same migrations.
- On a disposable server, configure one recurring post with no mention and
  one with a role mention. Confirm the first post appears only after the
  selected interval and that pause and resume do not duplicate messages.
  Let one write fail uncertainly and check that automatic publication
  stops until owner review.
- Configure bot updates in an empty dedicated channel. The first stable
  2.x release should be the oldest missing one; subsequent releases arrive
  one per synchronization turn, about seven minutes apart. Manually copy a
  bot-authored marker in a test channel only if you can still distinguish
  authorship: forged member text must not count as evidence.
- Publish a small toggle role panel, then click it with a regular account.
  Check both addition and removal. Edit the panel and confirm older buttons
  become unavailable. Include a critical role in a separate disposable
  panel only to verify that the two-step warning appears; delete that
  panel immediately after the test.

## 2.16.0 verification recovery and ticket retention

- Run `cargo test --locked --lib guard::verify` and
  `cargo test --locked --test runtime guard::verification` for challenge
  resume, stale panels, paused roles, upload recovery and exact single-use
  answer behavior.
- Run `cargo test --locked --lib retention` and
  `cargo test --locked --test runtime guard::ticket` for read-only closed
  channels, staff-only reopen, schedule cancellation, restart leases,
  evidence drift, byte-exact transcript comparison and one confirmed
  deletion. These tests use loopback gateways and disposable SQLite
  databases only.
- Run `cargo test --locked --test runtime guard::navigation` and
  `cargo test --locked --lib logbook` for private-page retirement and
  ticket-log delivery. Check that logs contain ticket numbers, actor labels
  and counts, never subjects, notes, reasons, codes or message content.
- Migration 0020 adds one log bit column with default zero. Migration
  0021 adds nullable schedule columns and a partial index;
  upgrading does not schedule any existing ticket. Rehearse both on a copy
  before production.
- On a disposable server, configure transcripts and a separate archive
  category before choosing automatic removal. Close a ticket as the
  requester and confirm ordinary members cannot write. Reopen it as staff
  before the deadline and confirm the schedule disappears. In a separate
  test ticket, let the deadline pass and check the archive entry, receipt
  and deletion. Change the owner or channel rules before another deadline
  and confirm the schedule disarms without deleting anything.

## 2.15.0 ticket channels and verification fix

- Run `cargo test --locked --lib rooms` for the synthetic channel lifecycle:
  setup nonces, delivery receipt checks, queue scoping, guest and staff
  tools, strict transcript reading, verified export and fail-closed
  deletion. The wire boundary is a local mock; no credential is involved.
- Run `cargo test --locked --test runtime verification` for the rule
  probing fix: mixed category, text and forum channels, invite and screen
  grants, deny rules rendered but never counted, and refusal of a
  zero-permission role assigned to ticket channels.
- On a disposable server, open `/setup` in the destination channel and
  select **Ticket**, then **Private channels**. Configure a real category
  and a dedicated staff role, publish the panel and open a ticket from a
  regular account. Check that the channel is invisible to outsiders, staff
  actions are refused for the requester, and invited participants gain and
  lose access exactly once. Close, archive and export with an archive
  category configured; confirm the archive entry is a private record and
  the original channel is not moved. Interrupt connectivity during an
  export and confirm the bot reports a pending or unknown state with
  manual verification guidance instead of retrying blindly.
- Server owners with an existing verification role should open `/setup`,
  review the changes in **Verification** and republish the verification
  panel: grant
  probing now accepts Create invites and Share screen and camera and
  evaluates all channel kinds correctly.

## 2.14.0 verification access

- Run `cargo test --locked --test runtime guard::verification`. Check the
  owner preview, multi-page confirmation, missing rules, privileged grants,
  changes before confirmation, persistence and stale panels after restart.
- On a disposable server follow the [channel example](guard.md#verification).
  Check visibility with a fresh account before and after the challenge.
  Confirm a failed code does not assign the role. Never test with an admin.
  Change a direct rule, wait for the gateway update and confirm that the
  bot pauses new grants until review. Reconfirm and publish a new panel.

## 2.13.1 navigation and destinations

- Run `cargo test --locked --test runtime guard::`. The mock gateway
  checks a failed private withdrawal, cross-channel and cross-user isolation,
  per-event channel choices across restart, and role and destination changes
  between preview and confirmation. No production channel is contacted.
- On a test server, switch from `/about` to `/permissions` and `/setup` in
  one channel. Check that the last private page remains usable. Keep another
  user's private page and a public `/ping` visible as controls. Older pages
  from a previous listener may still need **Dismiss**.
- Configure two restricted channels with disjoint log events. Check that
  member IDs go only to the intended channel and warning reasons stay private.
  Preview a verification panel in a third channel. Cancel once before
  confirming. Only the confirmed panel should appear there.

## 2.13.0 local checks

- `cargo test --locked --test runtime guard::` runs a loopback gateway and
  Wiremock. It checks public setup over three listener starts, missing
  context, explicit grants, revocation, a refused batch, lockdown and
  restoration, private verification and a changed verification role.
- `cargo test --locked --lib guard` covers bounded selections, preserving
  unrelated bits, distinct join counts, PNG upload, attempts, expiry,
  channel and server isolation, replay and case-insensitive answers.
- `cargo test --locked first_steps_upgrade` starts at migration 0012 with
  existing tenants. Run the ignored PostgreSQL test only on an empty,
  dedicated database: the ticket lifecycle uses fixed fixture IDs.
- A local rehearsal exercised 103 PostgreSQL interactions and 104 on
  SQLite, including simulated bulk writes, eight languages and a public
  panel followed by a private challenge. After one incorrect answer,
  entering the correct code in lowercase on SQLite produced exactly one
  role request for the configured member. The simulated client rendered 53 scenes at
  390 and 1350 px. The four previous greeting image failures were rechecked
  from their saved fixture payloads with eager image decoding.
- Before enabling public onboarding, check actual owner and non-owner
  command, menu, button and form permissions in a disposable server.
  Confirm role hierarchy, challenge images, invite grants, emoji creation,
  `SERVER_UPDATE` after edits and recovery using a separate staff account.
  Do not use the primary server for destructive tests.

## 2.12.0 release checks

- Test `--set-avatar`, `--set-banner` and `--set-status` against loopback
  profile fixtures, including a successful PATCH followed by unchanged data.
  An HTTP success alone must not count as a verified edit.
- With no Last.fm key, `/lastfm` must be absent. With a fixture key and
  admins, verify preview and registration agree. Exercise a current track,
  previous scrobble, refused redirects, oversized responses, mismatched
  names, scoped consent, restart and removal against Wiremock. These are
  not live Last.fm API checks.
- The release rehearsal covered 318 synthetic interactions on each of
  SQLite and PostgreSQL, including consent for fifteen emoji. The four
  new scenes were checked on actual card payloads. Sixty desktop and
  mobile renders in the simulated client had no missing images, visible
  emoji codes or horizontal message overflow. Help and role settings
  retained keyboard focus and reflowed at 320, 360, 675 and 768 px.
  Native button height, GIF playback and screen-reader output depend
  on the client.

## Read-only connection check

Run the command for your build from the directory containing `.env`:

| Build | Command |
| --- | --- |
| Windows archive | `.\quesadilla.exe --probe` |
| Linux or macOS archive | `./quesadilla --probe` |
| Source | `cargo run --locked -- --probe` |

With the official origin, expect `Matador accepted the bot credentials.` followed by `Received READY and disconnected.` The probe makes one authenticated `GET /api/v1/bot` and one WebSocket connection. It waits up to 15 seconds for `READY` after the handshake. It neither retries nor starts a command handler. The account may briefly appear online.

If authentication fails, check the application and token in the portal. If the gateway fails, check connectivity, shard settings and whether another instance is running. Do not paste credentials or the raw response into a report. A successful probe does not prove that commands are installed or that a user can post a notice.

## Tests that change server state

Run only with the operator's approval. Use synthetic text and two test servers, A and B. Never point this procedure at a production application.

1. Set `MATADOR_COMMAND_SERVER_ID` to A. Omit the deletion switch. Configure one publisher for A. Run `--commands` and `--check`. Confirm single-server scope, then run `--register` once and verify a successful exit.
2. Start the bot. Check `/ping`, `/help` and `/about` in A. If `/showcase` was explicitly enabled, test the menu, suggestions and form submission. Check response visibility from a second account. Confirm B's command list did not change.
3. Try `/announce` as a non-publisher, in a direct message and as the configured publisher. Only the last case should open the form. Confirm that a draft stays private, Discard posts nothing, and Post creates one public card in the original channel. Click again and check that no second card appears.
4. Submit another draft, wait five minutes, then try to post. Expect a private refusal. Restart and verify that a pending preview can no longer post.
5. Repeat `--register` with server B as the registration scope. Confirm the publisher from A has no rights in B. If testing a nonzero `MATADOR_SHOWCASE_NEEDS`, choose a known Matador mask and compare visibility for accounts with different permissions.
6. In a controlled session, interrupt the connection and restore it. Check for a fresh `READY` without duplicate replies or command replacement. Leave the bot idle for at least ten minutes, try `/ping` again, and stop with Ctrl+C.

Record the version, OS, duration and pass/fail per step. Use labels A and B instead of IDs. Distinguish a real installation from a simulated gateway in the report.

## Private 2.11.0

- **Catalogs: PASS.** `python locales/check.py` matched 633 entries per
  new language. Router tests switched through all eight settings, rebuilt
  the router and checked that another server stayed in English. This is
  coverage and token validation, not a native-speaker sign-off.
- **Storage: PASS.** SQLite migration 0011 preserved the contents of
  all 18 application tables in a synthetic 0010 database. Integrity and
  foreign key checks passed. The separate PostgreSQL test covered migrations,
  competing writes, ticket access and stale edits.
- **Loopback: PASS.** Each backend handled 318 interactions and seven
  simulated sends over two process starts. Fixtures included the three
  games, staff summary, revoked operator access and partial cleanup.
- **Layout: PASS at tested sizes.** The Matador web fixture rendered 167
  replies at both 390 and 1350 CSS pixels with no message overflow or
  missing images. Help also passed nested field overflow checks at 320,
  360, 675 and 768 pixels in all eight languages. At 390 pixels wide,
  Spanish admin Help went from 1392 to 1064 pixels high.
- **Keyboard and contrast: PASS on the sampled controls.** Tab advanced
  between native language buttons with a visible 2 px outline. The muted
  field label on the dark card measured 5.65:1. The client sets button
  height (32 px in this fixture). Physical touch, software keyboards,
  screen readers and actual browser zoom still need device checks.
- **Package: PASS.** The extracted Windows x64 binary reported 2.11.0.
  The offline catalogs contained 13 basic commands, 27 with server
  settings and 28 with both settings and announcements, without duplicates.

No registration, connection probe or live server changes were part of
these checks. Keep the local SDK checkout available when rebuilding.

## Private 2.10.0

The Windows release answered 213 interactions and sent seven fixture
messages over two process starts on each of SQLite and PostgreSQL.
The isolated upgrade from 0009 to 0010 preserved all 13 application
tables, including a synthetic conversation. The desktop and narrow
gallery covers 79 fixture responses, including the restore preview.

`tests/scenarios/onboarding.rs` checks owner permissions, invalid and
changed roles, duplicate arrivals, bots, personal additions and removals,
and a selective restore with missing channels and roles. The Discord
fixture tests parsing, restricted parents, duplicate names, unsafe links
and separation from Matador credentials. A separate test checks that a
changed FAQ answer cannot be sent from a stale ticket preview.

No live template fetch, resource creation, role assignment or restore
was performed. Before enabling in a sandbox, inspect gateway bot flags,
channel visibility and role permissions. Test a zero-permission role and
one public channel there before considering a larger import.

## Private 2.9.0

The release binary answered 186 synthetic interactions and seven sends in
two starts on each of SQLite and PostgreSQL. The local gateway covered
category buttons and menu selection, operator grant, claim and revocation,
return to the queue, internal notes, ratings, filter readback and both
confirmed and unconfirmed moderation outcomes. The DM fixture checked
opt-in and a generic payload. The committed runtime test checks that
changing channel, losing permission or replaying a confirmation cannot
publish another panel or submit another removal.

An isolated SQLite upgrade from migration 0007 to 0009 preserved all
eight application tables' existing columns, including a synthetic legacy
ticket and transcript. Integrity and foreign key checks passed. The
Matador web client rendered 63 fixture replies at 390 and 1350 pixels.
The renderer waits for image decoding before checking overflow.

These are local results. Before deployment, test private delivery with
two accounts in a sandbox. Confirm the public panel stays unchanged after
a category click, the member's submission is private, the other account
cannot read the case, and direct reminders work only after opting in.
Do not use a real sanction or filter change to test connectivity.

## Private 2.8.0

The offline listener test used a loopback WebSocket and HTTP fixtures for
123 replies across two process starts. Its synthetic `/clear count:4`
selected IDs 13, 12 and 10, excluded pinned ID 11 and did not touch ID 9.
The third DELETE returned 429. Torero 1.9.4 sent it once, and the bot
reported two out of three confirmed. The separate no-settings runtime
fixture checks mismatched cursors, permissions, cancellation and replay.

SQLite and a temporary PostgreSQL instance exercised simultaneous ticket
claims, stale replies, cross-server and cross-user access, paused intake,
closure and reopening. A local upgrade from the 2.7 executable preserved
greetings, icon records, language and the retired switch. Mocked native
filters preserved unknown fields and refused changes to stale values.

The web client rendered 48 selected replies at 390 and 1350 pixels using
synthetic data. Screenshots cannot prove private delivery or the live
permission shape. Verify those with two accounts before using real ticket
data. Only exercise deletion in a dedicated test channel with permission.

## Private 2.7.0

The loopback gateway handled 101 replies and seven synthetic sends across
two starts. It supplied the admin's username for preview, another username
on join and just an ID on departure. Both greetings used the expected name
and server. The Utility switch survived restart. The temporary PostgreSQL
database rejected stale switch updates.

The separate cleanup fixture used Wiremock only. It checked conflicting
callers and channels, missing permissions, invalid counts, cancellation,
expired policy revisions, replacement previews, pin exclusion and replay.
It recorded one DELETE against the exact mock message. No live deletion or
permission availability is implied. In the web client fixture the same
emoji rendered in card text, stayed literal in the button label and did
not appear via a separate button emoji field.

## Private 2.6.0

The Windows build handled 95 answers and five synthetic posts across two
starts with a loopback gateway. Italian setup saved two destinations without
installing emoji. Switching back to English kept the saved content. The second
pass exercised delayed icon installation, snapshot refresh and skipping the
offer for a complete pack. The selected language survived a process restart.
The dedicated PostgreSQL check covered migration and stale language writes.

The Matador web client rendered 25 fixture replies at 390 and 1350 px,
including both languages, installed and absent icons, and three-card review.
These checks do not establish live upload permissions or native app behavior.

## Private 2.5.0

Run `cargo test --locked --test runtime` to check icon rendering across
two servers and after a server update. The loopback Windows run covered
62 answers, five synthetic posts, a reconnect and a restart. It exercised
the ten-icon pack, slow installation and skipping an already complete pack.

With the Matador web app (build `239816d7aba3`) served locally, Chromium
rendered `:q_happy:` as an image in content, card text and field values.
Titles, field names, footers and buttons kept the literal code. The
three-card review and two-card interlude were checked at 390 and 1350 px
using fixture messages, not a logged-in account or the native phone app.
The simulated client also submitted `name` and `picture` in an emoji
request. This does not prove the live server will accept bot creation.

## Private 2.4.0

The setup tests cover stale second writes, draft navigation, cancel,
skip, expired consent and per-server icon records. The loopback gateway
test in `tests/runtime.rs` supplies occupied names and loses one create
response. Restarting the listener must not replay either creation.
The opt-in PostgreSQL test also exercises competing icon claims.

For a separately authorized live test, try the private `/help` shortcut
first. Inspect the icon preview and choose **Maybe later**. Test actual
installation only on a server whose administrator has approved the four
emoji. Check the server list for conflicts and confirm the client renders
the emoji. Neither local fixtures nor `--probe` establish this.

## Private 2.3.0

The local Windows binary sent four bundled GIFs and one custom PNG to a
loopback media endpoint. Repeating installation skipped the saved keys.
The gateway run covered 36 interaction replies, five synthetic channel posts,
two process starts and a reconnect. A separate SQLite upgrade from 2.2.0
retained a saved greeting's text, destination, activation and revision.

Regression tests cover an interrupted install, custom image removal, old
announcement previews, a different server's channel, lost administrator
access and channel deletion between selection and confirmation. These are
synthetic contracts, not evidence of live owner permissions. The tester
confirmed `/ping` playback in Matador. Verify the three other loops in
`/help` and both private greeting previews before enabling a greeting. Test owner mode
separately from the explicit administrator allowlist.

## Private 2.2.0

The local Windows run used 27 replies and five synthetic posts. It covered
the private Help shortcuts, access refusals, local picture keys, reconnect,
restart, duplicate joins, moves and pauses. The preview images approximate
client layout, not a live Matador session.

Before public distribution, compare a member, admin and publisher in the
real client. Check that Status and Refresh from Help never post publicly,
that `/ping` does, and that editing a greeting, cancelling a form and going
back all work on mobile. Verify the media keys separately from the PNGs.

## Verification for 2.1.0 and 2.1.1

- `cargo test --locked` covers the [panel and store](../src/app/greetings/tests.rs), CLI redaction, registration without a database, and a [gateway restart with file-backed SQLite](../tests/runtime.rs).
- For PostgreSQL, point `QUESADILLA_TEST_POSTGRES` at a disposable, dedicated test database. Run `cargo test --locked postgres_migrates_and_rejects_stale_edits -- --ignored`. This applies the migration and writes synthetic settings. Never use production storage.
- A loopback run with the Windows binary used 19 interaction replies and five channel posts across a reconnect and process restart. It verified isolation, duplicate suppression, channel changes and pausing. No real membership events or production credentials were used for this simulation.
- Live check on 2026-12-29: the gateway delivered slash commands with `kind: "command"`. Three attempts were unmatched on Torero 1.9.1. After the local 1.9.2 decoder fix, `/help` reached the handler, Matador accepted the reply, and the tester confirmed the command list appeared. This does not verify every component or membership event.
- Before deployment, check the native form, channel permissions, picture keys, button layout and private visibility on a dedicated Matador installation. Confirm that a real join and leave each trigger only their configured message. Do this only with permission.

## Verification for 2.0.0

| Check | Evidence |
| --- | --- |
| Bot identity and `READY` | Loopback checks for this release. The live probe on 2026-12-28 used 1.1.0, before the Torero migration. |
| No arguments and `--listen` with cleanup enabled | [CLI tests](../tests/cli.rs) check that the only request is the selected gateway shard, even when the handshake fails. |
| `--register` | [CLI tests](../tests/cli.rs) compare the deployed body to the offline preview and check that the process exits without a gateway request. |
| Saturated observer and exhausted cache | [Diagnostics test](../src/app/diagnostics/tests.rs) checks that activity updates the cache before filtering and that commands continue when the cache becomes unavailable. |
| Registration, reconnect, server isolation and announcement answers | [Local HTTP and WebSocket tests](../tests/runtime.rs) |
| Authorization, stale confirmations, double clicks and expiry | [Router tests](../tests/announcements.rs) |
| Matador client rendering, live command permissions, posting and sustained operation | Require the approved installation tests above. Not verified by the probe. |

For a restart test, stop the first process and run the same executable with `--listen`. Expect `/ping` to work without registration. This is an active bot, not a read-only check. If you change the command definitions, deploy them once with `--register` before restarting other shards.
