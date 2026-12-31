# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [2.18.0] - 2026-12-31

### Ticket panels and automatic removal

- Private-channel ticket panels can now use a custom card color and footer in
  addition to the existing title, text and artwork. Older templates keep the
  standard appearance, and invalid colors are rejected before they are saved.
- Scheduled ticket removal now resumes unfinished archive and export phases
  after a restart instead of stranding a closed ticket. The sweep keeps its
  durable leases and per-item timeout, uses keyset pagination and skips
  inactive servers without letting them consume the batch.
- Temporary deletion-evidence failures defer the destructive step for a
  later bounded attempt; confirmed owner, policy, template or history
  mismatches still disarm the schedule without deleting the source channel.
- A Matador rate limit during channel deletion consumes one of three durable
  automatic attempts. When the budget is exhausted, automatic removal stops
  and the ticket status carries manual-cleanup guidance. If Matador reports
  the recorded source channel as already absent, the cleanup is recorded as
  complete.
- Migration 0025 adds the durable deletion rate-limit count used across
  restarts.

### Navigation, setup and localization

- Automatic-removal delays and anti-raid thresholds now use Matador's native
  menus. Compatibility routes keep already published button cards usable.
- The setup hub and server settings surface verification, log channels,
  recurring posts and bot updates directly. Previously dead-end picker and
  error screens now provide a way back, and stale private pages are retired
  when a replacement opens.
- Missing artwork is restored across moderation, AutoMod, recurring posts,
  role panels, setup and update panels. The first-run checklist keeps its
  language choice in sync with the rest of setup without overwriting an
  intervening language change.
- Help now shows only commands that are actually registered. English and
  Italian forms of the `default` and `none` editor keywords are accepted,
  and the new interface vocabulary is included in all eight supported
  languages.

## [2.17.1] - 2026-12-30

### Fixed

- Bot update announcements are split into bounded cards that remain below
  Matador's card-length validation instead of failing with HTTP 422. The
  extract keeps complete bullets and sections in readable code-block text,
  preserves existing code examples, wraps long lines and links the full
  GitHub release.
- Role-panel and recurring-post image forms now use the same `picture`
  field convention as the other image editors. Copied Matador download
  links are accepted with optional query text or a common image extension,
  and the form label explicitly mentions GIFs.
- Role-panel appearance controls remain available while a dangerous-role
  acknowledgement is pending; publication still requires the same two
  confirmations. The private review immediately previews the selected image
  and color.

## [2.17.0] - 2026-12-30

### Recurring posts

- `/setup` now includes recurring posts for text or announcement channels.
  Owners can configure the title, message, optional image and card color,
  an optional role or mass mention, and an interval from 30 minutes to
  seven days. Limits are explicit: 25 active posts per server and 10 per
  channel.
- Every recurrence publishes a new message rather than editing or reusing
  the previous one. Mass mentions require an explicit warning and
  confirmation, and arbitrary member mentions are not offered.
- A bounded worker uses durable deadlines and short database leases. After
  downtime it publishes at most one missed occurrence and schedules the next
  deadline from the current time. Definite refusals pause the post; expired
  leases, timeouts and ambiguous writes become manual-check states instead
  of automatic duplicates.

### Bot update channels

- Owners can optionally dedicate one channel to stable Quesadilla 2.x
  GitHub Releases. Release facts are fetched live from GitHub with a
  bounded, conditional catalog cache; bundled changelog text is not used as
  the production source.
- The worker scans the newest channel history for bot-authored release
  markers before deciding what is missing. Empty or unsynchronized channels
  backfill stable 2.x releases oldest first, one release per sync turn with
  about seven minutes between posts. Markers already present in the channel
  are never posted again, even if the local database row is lost.
- Release cards preserve the original English notes with compact sections,
  bounded card counts and a link to the full release. Uncertain sends pause
  synchronization until the next channel scan can reconcile the write.

### Public role panels

- `/setup` now exposes configurable public role panels. A server can have
  up to 50 panels, each with up to 25 roles, custom labels, title, body,
  optional image and card color. Multiple panels may coexist in one
  channel.
- Panels support three modes: independent toggle buttons, a multi-select
  menu that aligns the member's listed roles with the selection, and one
  exclusive role group. Component IDs carry the panel revision, so stale
  clicks are rejected instead of applying an outdated role set.
- The owner review names administrative, moderation, invitation and direct
  channel-overwrite power. Critical roles require two explicit
  confirmations. Verification roles, ticket staff roles, automatic role
  rules, protected staff roles, bot-managed roles and roles the bot cannot
  structurally assign remain unavailable.
- Every public click rechecks the server, channel, person, live role risk,
  operational reservations, current membership and panel revision.
  Assignment uses the existing durable evidence pattern; API refusals are
  recorded and ambiguous writes are never retried automatically.
- Panel configuration is stored before publication. Lost message receipts
  leave the panel uncertain rather than creating duplicates, while explicit
  repair and deletion paths require owner confirmation.

### Storage and localization

- Migration 0022 adds recurring post storage, migration 0023 adds update
  channel state and release receipts, and migration 0024 adds role panels
  with exact role-risk evidence.
- The owner-facing automation and panel vocabulary is included in all
  eight interface languages.

## [2.16.0] - 2026-12-30

### Verification recovery and review

- A stale verification panel no longer strands a member on **Refresh
  required**. Pressing an older panel opens the current private panel;
  pressing **Verify** again resumes the active private image while its
  two-minute budget is still valid. Expired or consumed challenges offer a
  direct new image instead of requiring the member to restart the command.
- Upload failures and paused configuration explain the state with a retry
  control. Staff powers still pause verification; no check was weakened.
- The owner review groups channel rules with identical grants, keeps
  different visibility or deny rules separate, disambiguates repeated
  channel names and shows page counts. The caution about staff channels is
  on the final review page. A confirmed role grant uses the new open-gate
  scene.

### Ticket channel lifecycle

- Closed channel tickets are read-only for the requester and invited
  participants. Only a staff member other than the requester can reopen
  one. Reopening clears the assignment and close reason and restores write
  access after the permission writes confirm.
- Owners can explicitly opt new tickets into automatic removal after one
  hour, one day or seven days. The default remains indefinite retention,
  and existing tickets are never scheduled by upgrading.
- Automatic removal starts only after a confirmed close. Reopening or a
  manual archive cancels the clock. Configuration changes cancel pending
  schedules in the same transaction; editing panel text alone does not.
- At the deadline a single bounded worker revalidates the owner, approved
  room configuration, staff role, source channel and archive destination.
  It archives privately, exports the bounded text transcript to the
  separate archive entry, verifies the receipt and compares the complete
  history again before deleting the source channel. Any policy drift,
  missing evidence or changed history disarms the schedule; ambiguous
  writes stay locked for manual verification and are never retried.
- The close confirmation and staff tools disclose the delay, the verified
  text-export requirement and the loss of attachments. Migration 0021 adds
  only nullable scheduling fields and an index.

### Logs, navigation and artwork

- Migration 0020 adds an opt-in ticket lifecycle category for log channels:
  opened, claimed, released, closed, reopened, archived and deleted. Events
  are emitted only after confirmed state changes and carry the ticket
  number, never subjects, notes, reasons or message content.
- Staff log cards use localized titles and bounded context instead of raw
  operation codes. Batch actions are labelled, anti-raid alerts carry the
  distinct join count and threshold, and unknown future operations remain
  visible as text.
- Disposable private browsing pages replace the viewer's previous page
  concurrently across ticket, verification and log setup routes. Receipts,
  forms, denials, stale notices and shared panels are never withdrawn.
- Added monochrome pixel scenes for verification success, open tickets,
  the staff desk, closed tickets and archives. Older installations fall
  back to the existing arrival or ticket artwork until `--upload-art` adds
  the new scenes.

## [2.15.0] - 2026-12-30

### Ticket channels

- Opt-in private ticket channels. Open `/setup` in the destination channel,
  select **Ticket**, then **Private channels**: choose a real category and a
  dedicated staff role, optionally an archive category and text export, then
  configure and publish the panel. Each request opens its own channel visible
  to the requester, the frozen staff role and invited participants.
- Channel tickets support priority, internal notes (stored separately, never
  posted or exported), transfer to another staff member, renaming, up to five
  invited participants and saved answers from published FAQ articles.
- Closing leaves the requester and invited participants read-only and
  reopening restores write access; archiving removes their access. A
  transition is never reported before its permission writes are confirmed. Pending or unknown outcomes keep a durable marker,
  explain the manual check and are never retried blindly. `/ticket` shows
  preparation, recovery and export status at any time.
- Optional archiving creates a private archive entry channel for staff; it
  is not a move: the original channel stays in place. Text export uploads a
  bounded transcript (at most twenty pages, one thousand messages, one MiB)
  with authors and content only; internal notes are never included and
  attachments are neither copied nor exported. No data is sent unless the
  destination rules are verified immediately before upload. Exported
  transcripts stay in the archive channel with a recorded receipt.
- Channel deletion is explicit, admin-only and only possible after a
  verified export to a distinct archive entry while the source channel's
  history still matches the export byte for byte. When verification is impossible the bot refuses
  and explains manual cleanup instead.
- Existing desk configurations keep working unchanged; new requests can be
  switched to channels per server. The staff role remains reserved for
  exported archives even if the source channel is removed.

### Verification fix

- Rules in category, text and forum channels are probed correctly. Grants of
  Create invites and Share screen and camera are accepted, deny rules are
  shown but never counted as grants, and a zero-permission role assigned to
  ticket channels is refused with the reason. Server owners should open
  `/setup`, review the changes in Verification and republish the
  verification panel.

## [2.14.0] - 2026-12-30

### Verification and channel access

- Give verified members access to community channels through a dedicated
  role. Set the channel rules in Matador, then open `/setup → Verification`
  to review the role and publish in a public channel. See the
  [setup example](https://github.com/Hydr46605/Quesadilla/blob/v2.14.0/docs/guard.md#verification).
- Owners see the role's server permissions and direct channel rules in a
  private preview. The bot rejects staff powers and unknown grants.
  Changes to approved rules pause new assignments until reviewed again.
- The panel picker excludes channels with an explicit visibility denial
  for everyone on the channel or its parent. Verify access using a regular
  account. Quesadilla does not change server or channel permissions.
- Torero 1.11.0 supplies direct role flags. Migration 0018 preserves existing
  marker roles without approving new privileges. Back up the database before
  upgrading. No command registration or artwork upload is needed.

## [2.13.1] - 2026-12-30

### First Steps and Guard

This is the first public release since 2.12.0. It includes 2.13.0 and the
setup, logging and navigation fixes in 2.13.1.

- Server owners can choose a language, save a setup checklist and review
  bot permissions. Existing administrator assignments still work.
- `/verify` uses a private image challenge and a dedicated role. The
  [arrival](https://github.com/Hydr46605/Quesadilla/blob/v2.13.1/assets/brand/arrival.gif)
  and [guard](https://github.com/Hydr46605/Quesadilla/blob/v2.13.1/assets/brand/guard.gif)
  scenes are included in the bot.
- `/access` delegates individual actions to staff roles. `/guard` provides
  a private log and opt-in raid protection. `/mass` and `/lockdown` require
  explicit grants, current Matador permissions and confirmation.

### Setup and private navigation

- `/setup` now opens **Log channels** and **Verification**. Owners can
  route 13 event types independently per channel, choose a dedicated role
  and confirm a panel in another text channel. Existing servers start
  without channel notifications.
- Quesadilla asks Matador to withdraw the previous private navigation page
  for the same member, server and channel. If the client keeps it visible,
  use **Dismiss**. Public posts and unrelated replies are left alone.
- Show one setup summary. Review permissions separately without saving again.
  Skip the permission check when no shortcuts are selected.
- Illustrate the setup steps, about, language, security and permission views.
  Remove both installation links from servers that already have Quesadilla.

### Upgrade

Stop older listeners and back up storage before migrating. From 2.12.0,
apply migrations 0013–0017. From 2.13.0, only 0017 is new. Compare
`--commands` offline before using `--register`, which replaces the selected
catalog. Use `--upload-art` separately for missing pictures.

Public onboarding is opt-in. Verify owner recognition on a test server
before enabling it. See the
[operator guide](https://github.com/Hydr46605/Quesadilla/blob/v2.13.1/docs/guard.md)
for access rules, verification roles, log routing and recovery.

## [2.13.0] - 2026-12-30

### First Steps and Guard

- Opt-in `public` onboarding keeps existing administrator pairs. New servers can save a language, choose shortcuts, check the bot's visible roles and resume `/setup`. Owner recognition still requires validation on Matador.
- `/verify` offers a native panel, a private six-character image challenge and a dedicated non-privileged role. Two new animated scenes illustrate arrival and verification.
- `/access` maps server roles to individual staff actions. `/guard` shows the security log and opt-in join protection. `/mass` and `/lockdown` require separate grants, current native permissions and confirmation.
- `/permissions` separates user flags from bot role evidence. Icon retries reuse uploads after permission and rate-limit refusals. Unconfirmed creation requests are not repeated.
- Back up storage before migrations 0013–0016. Compare `--commands` offline before registration. Upload missing artwork separately. Read the [operator guide](docs/guard.md) before enabling staff actions.

## [2.12.0] - 2026-12-30

### Moonrise

- The bot's new [animated profile banner](https://github.com/Hydr46605/Quesadilla/blob/v2.12.0/assets/brand/moonrise.gif) and [avatar](https://github.com/Hydr46605/Quesadilla/blob/v2.12.0/assets/brand/avatar.gif) ship with each archive. Explicit `--set-avatar`, `--set-banner` and `--set-status` commands verify the result without changing other fields.
- Four illustrated panels for roles, moderation, FAQ and backups. Five new server emoji bring the optional pack to fifteen. Existing names are skipped.
- Optional `/lastfm` shows the current track, recent listening history and total scrobbles. Preview a public profile, save it for yourself on this server or forget it. Requires `LASTFM_API_KEY` and configured server settings. No background polling or writes to Last.fm.
- The published [Torero 1.10.0](https://crates.io/crates/torero/1.10.0) SDK replaces the sibling checkout. A single clone now builds with `cargo build --locked`.

### Since the last public release

Version 2.12.0 includes eight interface languages, guided greetings, tickets
and staff queues, optional roles, FAQ, manual moderation, native AutoMod,
Discord template previews, server layout backups and private games.
See the [operator guide](https://github.com/Hydr46605/Quesadilla/blob/v2.12.0/docs/greetings.md)
for access rules and import limits.

### Upgrade

Back up the database and stop older listeners before migrating. Migration
0012 adds per-server listening preferences. Compare `--commands` with the
installed definitions before using `--register`, which replaces the selected
catalog. Run `--upload-art` for missing card images and restart the listener.
Install missing emoji separately from `/setup`. No profile changes run at startup.

## [2.11.0] - 2026-12-29

### Added

- Server-wide Spanish, Japanese, Simplified Chinese, Hindi, Russian and Ukrainian. The six catalogs are embedded in the executable.
- Private `/flip`, `/rps` and `/teams` without a storage requirement.
- A staff queue overview linking to open, waiting, urgent, unassigned and personally assigned tickets.
- A fork walkthrough, offline vocabulary check and migration tests.

### Fixed

- Show cleanup in Help for eligible non-admin moderators. Give `/config` a title matching its scope.
- Clear open-queue filters in the archive and reject ambiguous template resource IDs.
- Accept Japanese and Chinese separators in `/choose` and reject duplicate options regardless of case.

### Upgrade

Back up the database before migration 0011. Stop older listeners before selecting a new language. Inspect `--commands` and register the new definitions separately. Existing messages, role rules and panel posts are not rewritten.

## [2.10.0] - 2026-12-29

### Added

- Owner-reviewed join roles and optional `/roles` memberships, with a
  private activity log and no automatic backfill.
- `/template` previews a public Discord server template. `/backup` saves
  five Matador layouts per server. Both create only reviewed, missing
  channels and zero-permission roles. No permissions or history are copied.
  Category placement remains manual.
- `/faq` searches server answers. Assigned operators can preview and
  send a published answer directly from a ticket.
- `--backup-sqlite DIR` copies and checks a configured SQLite database
  without starting the bot. The copy contains private data.

### Upgrade

Back up the database before migration 0010. Review the four additions
with `--commands` before registration. No rule, import or backup runs
automatically on startup. This private build uses Torero 1.10.0.

## [2.9.0] - 2026-12-29

### Added

- Public ticket panels with custom copy, artwork, buttons or menu, up to
  six intake questions by category and a private preview before posting.
- Server-scoped operators, queue filters, priority, staff notes, case
  numbers, optional DM reminders and ratings after closure.
- Owner-reviewed `/kick`, `/ban` and `/unban` with a private action log.
  Torero 1.9.5 checks the gateway bot identity and avoids moderation retries.
- Native AutoMod word and mention edits, `/member` and `/permissions`.

### Migration

Back up storage before running migrations 0008 and 0009. The open-ticket
limit now applies per category. Existing requests use the first category.
Do not run old listeners against the upgraded schema. Inspect `--commands`
before registering the five additions. `--upload-art` can install the
optional ticket illustration; starting the listener does not publish panels.

## [2.8.0] - 2026-12-29

### Changed

- `/clear` requires current channel permissions, not a feature switch or
  a configuration administrator. The 2.7 switch is ignored, including
  previously disabled rows. The bot checks the selected window with the
  history cursor, skips pins and never backfills from older messages.
  Torero 1.9.4 does not repeat a DELETE after HTTP 429.
- `/id`, `/clear`, `/channel`, `/roll` and `/choose` run without a database.
  Listeners retain a bounded server directory for channel verification.
- `/setup` and `/config` link to moderation and ticket settings. Find
  immediate utilities in `/help` instead.

### Added

- `/ticket`: private conversations, staff queue, claim and release, replies,
  intake controls, close confirmation, archive and reopening.
- `/mod`, `/warn` and `/warnings`: private warnings with a review step,
  member history and revocation. No automatic punishment.
- `/automod`: inspect Matador filters and confirm supported link and
  invitation filter changes without reading the server's message stream.

Back up the database before migrations 0006 and 0007. Review the list of
configuration admins: these people have staff access to ticket transcripts
and warnings. Register the new command catalog explicitly.

## [2.7.0] - 2026-12-29

### Added

- `/setup` now opens server sections: automatic messages, Utility, icons,
  language and the announcement editor for authorized publishers.
- With server settings configured, `/id` displays the caller's IDs privately
  and `/server` reports visible channel, role and emoji counts to admins.
  `/clear count:1..10` is off by default. Migration 0005 stores the per-server
  switch. Deletion requires fresh permissions and a separate confirmation.
- `{username}` and `{server_name}` expand in greeting titles and bodies.
  Missing names fall back to their corresponding IDs.
- Three new animations: observatory, cable car and lighthouse.

### Changed

- Select a channel before each preview. Edit either greeting directly from
  review. Italian labels and instructions now describe each action.
- Private source builds use Torero 1.9.3. Back up the database before
  upgrading. Update the command catalog explicitly for the new commands.

## [2.6.0] - 2026-12-29

### Added

- Choose English or Italian for the server from `/setup` or `/config`. The fourth migration stores this separately from messages. Existing greetings and announcement text are never translated.
- Three new monochrome animations mark setup, the icon break and successful completion. `--upload-art` reuses existing media receipts.

### Changed

- `/setup` shows the current channels, paused greetings and private drafts together. Keep one or two drafts, edit their text, channel, image and style directly, then save once. Removing a draft never disables a saved greeting.
- Review lets you revisit just the icon choice or the greetings. Returning from the editor keeps the previous icon choice. Full packs skip the offer.

## [2.5.0] - 2026-12-29

### Changed

- `/setup` keeps edits private through the optional icon break. Review destinations and one card per greeting together, then save once. Use **Customize** for text, image and style.
- `/help` separates server tools from everyday commands. `/config` shows greetings and icons in separate cards and offers direct access to the pack.
- Ten original emoji now appear in replies when the server lists their exact names. Titles and buttons remain plain. A complete pack skips the offer.
- A refused emoji now identifies the name, HTTP status and number added. The new preview has a separate local key, leaving the 2.4 strip and existing GIFs untouched.

## [2.4.0] - 2026-12-29

### Added

- `/setup` walks assigned admins through Welcome, Goodbye, both or just server icons. Review and save the selected greetings together. `/config` still edits one greeting at a time.
- The optional "Make yourself at home." step offers four original server emoji. A per-server installation record protects against repeated clicks, restarts and uncertain create responses. Live emoji support is unverified.
- `--upload-art` also installs a preview strip for the wizard. It does not create server emoji.

### Changed

- `/help` offers Start setup to administrators. Use the sibling Torero checkout with `ServerSnapshot::emoji_names()` for this private build. Back up the settings database before the third migration.

## [2.3.0] - 2026-12-29

### Added

- Choose a text or announcement channel in the same server for each greeting. Editing from another channel no longer changes the destination on save.
- Preview and save a custom image per greeting. Announcement drafts also accept a picture before publication in the original channel.
- `--upload-art` installs the four bundled scenes. `--upload-image FILE` returns a single media key. Neither operation runs on startup or changes the bot profile.
- Experimental `MATADOR_CONFIG_ADMINS=owner` mode requires a matching server owner and a fresh administrator mask on every interaction. Keep explicit assignments until those fields are verified live.

### Changed

- New art installs use animated GIFs for `/help`, `/ping`, Welcome and Goodbye. Each scene has its own pace and a matching still PNG. Existing media keys are not replaced.
- The private build uses the sibling Torero checkout with channel names and the `interaction-permissions` feature. Enabling `/config` also enables a bounded server directory.
- The second database migration adds an optional picture key. Existing greetings keep their style, destination and activation state.

## [2.2.0] - 2026-12-29

### Changed

- Private build. `/help` opens a private card with shortcuts to status, about, server settings and announcement drafts where permitted. Each destination rechecks access.
- Use neutral cards for commands, greetings and errors. Remove the `/about` color picker. A public `/ping` stays public; checking status from Help stays private.
- Add four monochrome cursor illustrations and optional `MATADOR_HELP_PICTURE` and `MATADOR_PING_PICTURE` keys. No upload occurs. Skip the duplicate greeting style when artwork is absent.
- `/showcase` is now a development command. Only a nonzero `MATADOR_SHOWCASE_NEEDS` includes it in the catalog. Review `--commands` before explicitly replacing an older catalog. Old style buttons are retired.

## [2.1.1] - 2026-12-29

### Fixed

- Answer slash interactions delivered as `kind: "command"` instead of silently dropping them. The same commands still accept `kind: "chat"`. No re-registration is needed for this fix.
- This private build uses local Torero 1.9.2. Restore the exact crates.io dependency before public distribution.

## [2.1.0] - 2026-12-29

### Added

- Optional `/config` panel for separate welcome and goodbye messages. Preview, edit, style, move or pause each greeting privately.
- Per-server SQLx settings with SQLite and PostgreSQL migrations, stale-edit checks and bounded membership event delivery.
- Two original greeting illustrations and optional Matador picture keys. No automatic uploads.

### Changed

- `/ping` includes process uptime and an in-place Refresh button. `/help` shows `/config` to assigned administrators.
- Leave the new settings unset to run without opening a database. Register once to update descriptions or enable `/config`.

## [2.0.0] - 2026-12-29

**Breaking change: starting Quesadilla no longer installs commands.** With no arguments the bot behaves like `--listen`. It answers interactions, including approved announcements, without replacing or deleting the catalog. Use `--probe` if you only want to check connectivity.

**Migration from 1.x:** If the same commands are already installed, simply restart. For a new installation or changed catalog, run `quesadilla --commands` and `quesadilla --check`, verify the scope, then run `quesadilla --register` once. Start the listeners only after it succeeds. Use one process per shard, not one registration per shard.

- Only `--register` can replace commands and run the optional global cleanup. It exits without connecting to the gateway. An interrupted registration now exits unsuccessfully because the remote outcome may be unknown.
- Existing `.env` settings and the four default commands plus optional `/announce` are unchanged. The executable includes [Torero 1.9.1](https://crates.io/crates/torero/1.9.1), per-shard diagnostics and the optional server cache introduced in 1.3.0.
- Source integrations should replace `Startup::RegisterAndListen` with separate `Startup::RegisterOnly` and `Startup::ListenOnly` invocations.

## [1.3.0] - 2026-12-29

Quesadilla now uses [Torero 1.9.1](https://crates.io/crates/torero/1.9.1). Existing command definitions and publisher checks are unchanged.

**Migration:** In this version, starting without arguments still replaces the selected command list. Switch deployment scripts to `quesadilla --register` once when definitions change, then `quesadilla --listen` for each shard. The next major version will listen by default.

- `--register` deploys the catalog and exits without starting the gateway. Review `--check` first, especially if server-scoped cleanup is enabled.
- `MATADOR_WORKERS` and `MATADOR_QUEUE_CAPACITY` tune per-shard concurrency. The defaults remain 8 workers and 64 pending interactions.
- The bot filters unused gateway activity and no longer reconstructs a server directory from potentially dropped observations. Set `MATADOR_CACHE_ENTRIES` to opt into the bounded SDK cache.
- Logs show cumulative runtime counters every minute and after worker shutdown. These counters contain no interaction content or user identifiers.

## [1.2.0] - 2026-12-28

Quesadilla now runs on [Torero 1.1.0](https://crates.io/crates/torero/1.1.0). The SDK is part of the executable. You don't need to install Rust or Torero to run a release build.

**Upgrading from 1.1.0:** Keep your `.env` and replace the executable. If the same commands are already installed, restart with `--listen`. Starting without arguments still replaces the selected catalog. Run `--check` to review that plan first.

### Added

- `--listen` starts the gateway and answers interactions without registering or deleting commands. Use it for restarts and additional shards. Use `--probe` instead if you only want to test connectivity.
- Each release runner now checks the version, help and command catalog of its native binary before packaging it.

### Changed

- Torero handles HTTP, WebSocket events, typed commands and bounded workers. Quesadilla keeps its own permissions, drafts, command registration policy and shutdown signals. The five command definitions and announcement workflow are unchanged.
- The bot ignores unregistered names and mismatched interaction kinds instead of sending a fallback reply. Torero skips interaction payloads over 256 KiB. Startup refuses to replace a catalog with an empty list.
- Startup API errors report the method, route template and HTTP status without server-provided text.

**For source users:** The application no longer ships `quesadilla::matador` or a custom router. Import `torero::{Client, Router, Context, Reply}` directly. See the [command example](https://github.com/Hydr46605/Quesadilla/blob/v1.2.0/README.md#add-a-command).

## [1.1.0] - 2026-12-28

Upgrading from 1.0.0? Keep your `.env` and replace the executable. Announcements are off by default. Use `--check` to review command scope before starting the bot.

### Added

- Optional `/announce` for server notices. A configured publisher drafts a card, reviews it privately and can post it once in the original channel. Set `MATADOR_ANNOUNCERS` to enable it.
- `--probe` checks the bot identity and gateway `READY` on the official Matador service without replacing commands or answering interactions.
- MIT terms for code and documentation, a separate brand notice, and contributor, security and live verification guides.

### Changed

- `--check` reports the registration scope without printing the server ID. Interaction workers no longer log interaction IDs.
- Conflicting context IDs no longer resolve to the first value. Announcement handlers refuse missing or ambiguous identities.

### Verification

The read-only probe reached `READY` on Matador. Local HTTP and WebSocket tests cover announcement previews, one-time confirmation, server isolation and reconnects. Posting announcements on a live server has not been verified.

## [1.0.0] - 2026-12-28

### Added

- Offline `--help`, `--version`, `--commands` and `--check` modes. The check reports command scope, destructive cleanup, shard and permission settings without contacting Matador.
- A command catalog pairs each definition with its handler. `/help` lists unrestricted commands privately.
- `/about` now opens a private card with three native color buttons. Each choice updates that card, not the application profile.
- `MATADOR_SHOWCASE_NEEDS` sets the decimal Matador permission mask for `/showcase` visibility. Zero remains the default.
- Native `previews: false` for answers and channel messages, and typed red, green and blue action buttons.
- A local end-to-end test covers registration, READY, malformed interaction recovery, a `/ping` answer and shutdown.
- `cargo test` compiles and runs the command example in the English setup guide.

### Changed

- Startup reads `.env` only from the working directory, without mutating the process environment. Files must be UTF-8 and at most 64 KiB. Process variables take precedence.
- Empty or padded origins, padded tokens, the example token and signed shard numbers now fail validation. Move any parent-directory `.env` before upgrading.
- Rust callers now receive a typed result from worker submission. Tokens no longer expose public string accessors or interaction-token serialization. Transport and payload errors retain less remote detail.
- Ctrl+C can stop registration as well as the gateway. Unix processes also handle SIGTERM.

### Fixed

- The gateway waits for READY before dispatch, starts its READY deadline after connecting and skips malformed interactions without discarding the session.
- Queue waits count against the handler deadline. Idle channel windows expire on subsequent traffic.
- Duplicate option keys, missing array values and ambiguous option names fail parsing. Showcase replies no longer repeat arbitrary user input.
- HTTP and WebSocket clients validate origins independently. Interaction errors omit response bodies, and diagnostics omit malformed dotenv lines, raw gateway errors and transport traces.

## [0.5.0] - 2026-12-28

### Added

- Multi-guild command registration defaults to Matador's global application command list, with `MATADOR_COMMAND_SERVER_ID` available only as an explicit single-server development scope.
- Typed `ServerId` values now distinguish server identity at configuration, registration, interaction-context, gateway-event, and command-row boundaries.
- `READY` parsing extracts visible server ids into a privacy-minimized `ReadyEvent`; server names, members, channels, and other metadata are discarded at the boundary.
- Opportunistic `SERVER_CREATE` and `SERVER_DELETE` parsing supports direct, direct-object, and bounded nested `server` id shapes while ignoring unknown shapes for forward compatibility.
- An owned in-memory server installation set is repaired from `READY` and updated by supported lifecycle events without becoming an authorization oracle.
- Typed zero-based `GatewayShard` configuration through `MATADOR_GATEWAY_SHARD=index,count`, with one process owning one gateway connection.
- Opt-in server-scoped command-row pruning through `MATADOR_DELETE_SERVER_SCOPED_COMMANDS=true`, valid only in global registration mode and bounded to four concurrent idempotent deletes.
- GitHub Actions validation covers workflow syntax, formatting, Clippy, tests, builds, and strict RustSec audits, with a weekly audit of the committed lockfile.
- Tag-driven release automation validates version/changelog alignment and publishes Linux, Windows, and macOS binaries with SHA-256 checksums.
- README quick-start, configuration, command, verification, security, and release documentation.

### Changed

- Command registration orchestration is represented by the `Global`/`Server` enum so incompatible pruning and scoped-registration states are unrepresentable.
- New machine-valued configuration inputs reject empty or padded values instead of silently treating them as absent.
- Future storage guidance is explicitly multi-guild tenant-aware.

### Removed

- `MATADOR_TEST_SERVER_ID` is no longer a configuration input. A non-empty legacy value now fails startup explicitly as a migration guard instead of silently changing command registration scope.

## [0.4.1] - 2026-12-28

### Fixed

- Repeated option names in array-shaped interaction input are rejected instead of overwriting earlier values.
- Non-idempotent `POST` message creation no longer receives a blind retry after a server `429` response.
- Non-finite `Retry-After` values now fall back to the bounded default delay instead of reaching duration construction.
- Invalid Matador id errors no longer echo untrusted input into diagnostics.

### Changed

- Interaction worker internals, naming, and contract-test fixtures were tightened without expanding the public feature surface.

## [0.4.0] - 2026-12-28

### Added

- Bounded interaction workers with eight workers, sixty-four queued interactions, gateway backpressure, end-to-end deadline enforcement, handler cancellation, panic isolation, and owned graceful shutdown.
- Interaction follow-up client operations for editing (`PATCH`) and withdrawing (`DELETE`) answers.
- `MessagePayload` and narrow channel-message send, edit, and delete client operations.
- A client-owned per-channel sliding-window limiter for the documented ten messages per eight seconds.
- Contract and unit coverage for follow-up methods, message paths, local payload validation, worker deadlines, bounded concurrency, queue backpressure, panic recovery, and shutdown abortion.

### Changed

- Gateway interactions are now processed concurrently inside the bounded worker owner instead of sequentially in the gateway read loop.
- Shared component count validation is centralized for interaction responses and channel messages.
- HTTP request construction and retry helpers are separated from the public client operations.

## [0.3.0] - 2026-12-28

### Added

- Typed interaction event parsing for command options, menu values, and optional contextual channel, server, person, and message ids.
- Defensive normalization of interaction options from object or array wire shapes, with scalar-only values and explicit null-as-absence handling.
- `InteractionContext` read model with typed option accessors, contextual ids, component arguments, and interaction-kind predicates.
- Async `InteractionRouter` with command, button, menu, form, and suggestion handler registration, exact routing, and colon-prefix component routing.
- `/showcase` scaffold command demonstrating native cards, action and link buttons, menus, forms, suggestions, and in-place updates.

### Changed

- Unknown or unsupported interactions now use interaction-neutral private error wording.
- Gateway interaction payloads are boxed to keep gateway event representations compact as interaction data grows.

## [0.2.0] - 2026-12-28

### Added

- Native Matador wire types and builders for cards, card colors, card pictures, action and link buttons, menus, choices, forms, and form fields.
- Command definitions for chat, message-context, and person-context commands, typed option kinds, suggestions, choices, and stringified permission masks.
- Full interaction response composition for content, cards, buttons, menus, forms, suggestions, privacy, wait, and update flags.
- Local validation for documented or live-observed component limits, card content, menu choice counts, link URL schemes, credentials in URLs, component identifiers, and card color shape.
- Research notes and design amendments from disposable live probes of Matador's native component behavior.

### Changed

- Interaction responses are validated before transport, including the documented maximum counts of 10 cards, 25 buttons, and 5 menus.

## [0.1.0] - 2026-12-28

### Added

- Initial Rust scaffold for a Matador application bot.
- Typed configuration, Matador REST client, WebSocket gateway listener, command router, `/ping` and `/about` commands.
- Contract and unit tests for configuration, routing, gateway events, and Matador API requests.
