# Server administration

## Guided setup

For the first visit in `public` mode, see [First Steps and Guard](guard.md).
That guide also covers verification, delegated staff actions and lockdown.

Open `/setup` or **Start setup** in `/help` as an assigned administrator.
Choose **Auto messages** to see live, paused and unconfigured greetings.
Choose **Welcome**, **Goodbye** or **Both**. For each one, select the
destination and inspect the private preview. Use **Channel** to go back
without losing the current text. Continue to the next greeting or the
optional icon break. **Include icons** and
**Maybe later** both lead to a private review. If the whole pack is visible,
you go straight to review. The first card lists your choices, followed by
the greetings in the same order. Saving turns on only the selected greetings
in one transaction, even if one was previously paused. If another admin
changes either selected greeting before you save, neither edit is applied.
**Cancel** exits before saving. Starting a new panel replaces your previous
draft on this server. Each step expires after five minutes. From review,
edit either greeting without repeating the other or the icon choice.
**Change selection** lets you exclude a greeting without disabling it.

## Roles and frequently asked questions

Open **Roles** in `/setup` as the configured owner with Manage roles or
Administrator in a known text channel. Use a dedicated role, not the
server default, a bot role or a staff role. Check access to private
channels in Matador before enabling any rule. The bot can inspect only
the channels it sees. Matador must also allow the bot to manage the role.

- **On join** adds up to three roles for future human arrivals. The
  only allowed flags are viewing channels, messaging, history, reactions,
  application commands, connecting and speaking. Greetings can stay off.
- **Optional roles** offers up to ten zero-permission roles through
  `/roles`. Members confirm additions and removals for themselves.
- Rules require a positive role position and no overrides in visible
  channels. Missing permissions, omitted overwrite lists or changes to
  the approved role name, owner or permissions block assignment. The
  current member must have a known role list and an explicit non-bot flag.
  Missing events are not replayed. Removing a rule does not revoke roles.
- **Activity** shows the last eight attempts. The database keeps up to
  50 results per server, including the member ID, role name and time.
  Check uncertain results in Matador before taking further action.

Configured admins can publish, replace and withdraw up to 20 questions
with `/faq`. All members can search questions and answers with the
`search` option. Withdrawing an answer unlists it; its slot may be
reused. In a claimed ticket, choose **Saved answers**, check the exact
text and confirm. An edit or reassignment invalidates that preview.
Past ticket messages are independent of subsequent FAQ changes.

### Public role panels

Open **Role panels** in `/setup` as the configured owner with Manage roles
or Administrator. A server can publish up to 50 panels and each panel can
offer up to 25 roles. Several panels may coexist in one channel. Choose
one mode: independent toggle buttons, a multi-select menu that aligns the
member's listed roles with the selection, or one exclusive group. Title and
text are collected first; custom labels, image/GIF and card color are optional
follow-up controls in the review step.

The review names administrative, moderation, invitation and direct
channel-overwrite power. Critical roles require two explicit confirmations.
This is intentionally possible but should be rare: members can grant those
roles to themselves without another approval step. Verification roles,
ticket staff roles, automatic role rules, protected staff roles, bot-managed
roles, `@everyone` and roles the bot cannot structurally assign are not
offered.

Configuration is saved before publication. Editing increments the panel
revision and updates the existing message; moving a panel requires deleting
it and publishing a new one. If a create receipt is lost, Quesadilla marks
the panel uncertain instead of publishing a duplicate. Check the channel,
then use the explicit repair control. Every click revalidates the panel,
server, channel, member, role risk and operational reservations. Refusals
are recorded in the role activity log; ambiguous role writes are never
retried automatically.

## Automation

### Recurring posts

Open **Recurring posts** in `/setup`. Choose the destination, mention
target and interval, then review the private preview before saving. Card
color and image/GIF are optional follow-up controls in that preview. A post
can use no mention, one server role, `@here` or `@everyone`; arbitrary
member mentions are not offered. Mass mentions require an explicit warning
and confirmation. Intervals are whole numbers from 30 minutes to seven
days. At most 25 active posts are available per server and 10 per channel.

Each recurrence publishes a new message. The worker uses durable deadlines
and short database leases. If the bot was offline across several deadlines,
it publishes at most one occurrence and schedules the next one from the
current time. Pausing is reversible. Deleting a post does not delete
messages already published.

A definite Matador refusal blocks the post. A timeout, lost response,
interrupted worker or expired lease marks it uncertain. Quesadilla does not
retry those writes automatically because the original message may exist;
inspect the channel and use the explicit resume or disable control.

### Bot update channel

Open **Bot updates** in `/setup` and choose a dedicated channel. Members
should not be able to delete or imitate release posts there. The worker
fetches stable, non-draft, non-prerelease Quesadilla 2.x releases from
GitHub, caches the catalog and scans the newest channel history for
bot-authored markers before posting.

An empty or unsynchronized channel backfills missing releases oldest first,
one release per synchronization turn with about seven minutes between posts.
A marker already present in the channel is sufficient evidence and is never
posted again, even if the database lost its receipt. Release notes remain in
English and oversized content links back to the full GitHub Release instead
of being silently truncated. Ambiguous sends pause synchronization until the
next scan can reconcile the channel.

## Server layouts

Both commands require the configured owner with current Administrator
permission. Open `/template` and enter a code or `https://discord.new/CODE`
link, not an invite. Quesadilla sends only the code to Discord's public
template API, never a Matador token. It does not follow redirects.

`/backup` saves the latest five confirmed layouts in this server's bot
database. Saving a sixth replaces the oldest. Select one to compare it
with current visible roles and channels. Snapshots store names, types
and category hints, not permissions, assignments, topics, chat history,
tickets, user accounts or bot configuration.

Both flows preview at most five creations per confirmation. Omit items
individually, skip a group or cancel. Existing names are matched without
case distinctions, separately for channels and roles. Unsupported types,
duplicates, missing overwrite data and channels with overrides or
restricted parents are excluded. Discord age-restricted channels are
skipped. Check all names before approving: **new channels are top-level
and can be public**. Assign categories manually. New roles have zero
permission bits. Nothing reorders or deletes existing server resources.

Creation stops on an API failure. Prior successes stay in place. A
receipt prevents automatic re-creation on stale gateway data or an
unknown outcome. Inspect Matador first: an unresolved receipt can
continue to suppress that name. Do not treat this as an exact clone.

### Full operator backup

Use the same working directory, `MATADOR_CONFIG_ADMINS` and
`QUESADILLA_DATABASE_URL` as the listener. With SQLite, run
`quesadilla --backup-sqlite private-copy-01` in a private location.
The target directory must not exist. No token or gateway is needed.
The command uses a read-only source, `VACUUM INTO`, then integrity,
foreign key and migration version checks. A failed run can leave an
unverified copy. Keep verified copies off the bot host and restrict
access: they contain every server's private tickets and moderation data.
Keep configuration and artwork keys separately. For PostgreSQL use
the database operator's `pg_dump` and restore procedures.

To recover, stop listeners, retain the current database separately and
test a working copy of the backup in an isolated environment. Point
the listener at the restored file in a fresh directory, not at a live
database's WAL or sidecar files. Check the server and admin configuration
before reconnecting. Older copies may re-enable earlier role rules.

## Utility

`/id`, `/channel`, `/permissions`, `/member`, `/roll`, `/choose`,
`/teams`, `/rps`, `/flip` and `/clear` work without a database
or feature switch. With server settings, `/server` shows administrators
what the gateway reported. Unknown counts do not mean zero.

For `/teams`, enter 2 to 24 different names, up to 32 characters each,
without mentions. Separate names with `,`, `、` or `，`. The optional
`count` is 2 to 6 teams, never more than the number of players. The bot
shuffles and deals names in turn, so teams differ by at most one player.
It does not assess skill, store a roster or create Matador roles.
The results of all three games are private. `/choose` accepts the same
separators and treats names differing only in case as duplicates.

### Cleanup

The `server_utility` rows from 2.7 are preserved but no longer used.
The caller must have current `MANAGE_MESSAGES` and `READ_HISTORY`
bits or `ADMINISTRATOR` on the command and button. If Matador omits them,
cleanup cannot run. The bot needs history, pin and deletion access.

`/clear count:5` examines the latest five messages in the current text
channel. Numeric IDs suggest a window, then the bot checks that requesting
messages after its oldest ID returns exactly the other IDs. A mismatch,
including a concurrent arrival during that check, cancels the preview. Pinned
messages are excluded without backfilling. Review the exact IDs privately.
One selection per server/channel is valid for 30 seconds, for its author
only. A new selection or restart invalidates it. Confirmation
rechecks pins and never selects additional messages. Deletion is sequential,
not atomic. A pin added after the last check cannot be protected by an
atomic condition. Stop on the first uncertain result or deadline and check
the channel before trying again. There is no undo.

## Support and moderation

Back up the database before upgrading. Migration 0008 replaces the index
that allowed only one open ticket with a per-category limit. It assigns
existing requests to slot zero and retains their transcripts. Migration
0009 adds the moderation action log. Do not mix old and new listeners.
`MATADOR_CONFIG_ADMINS` grants staff access, including the ability to read
all tickets and warning records for each configured server. In explicit
mode a server missing from that list cannot accept tickets. In owner mode
the same owner and current administrator checks as `/setup` apply to staff.

### Publish a support panel

1. Run `/setup` or `/config` in the destination channel and select **Ticket**.
   Edit the public title, introduction and image. An image may be a Matador
   key, a media link, `none` or `default`. These edits save immediately.
2. Open **Categories** to edit Support, Report or Appeal, hide a topic or
   add one. Up to six slots are available. Each has a label, explanation
   and question. Changing a slot does not rename historical tickets.
3. Choose buttons or a single menu. **Preview panel** shows the channel.
   Only **Publish here** posts publicly. It requires a current administrator
   flag or both send and manage messages permissions in a known text channel.
   Posting creates a new message. Earlier posts keep their text; selecting
   an outdated topic returns the current panel privately.
4. Use **Operators** to grant a known member access by ID after review.
   Up to twelve extra operators can read all categories, internal notes and
   archived requests. This does not grant access to `/config` or `/mod`.
   Revoking a delegation returns its open assignments to the queue.

### Ticket channels

Private channels are the opt-in intake for new servers. Open `/setup` in the
destination channel, select **Ticket**, then **Private channels**: choose a
real category and a dedicated staff role, configure and publish the panel
there. The panel editor supports custom title and text, optional artwork,
an optional card color and an optional footer; leaving those fields unset
keeps the standard panel. The bot needs Manage channels and Manage roles
(or Administrator), and the Server members toggle must stay on. Do not
reuse the verification or automatic roles: the frozen staff role reads
every ticket channel, including archives. Existing desk configurations
keep working unchanged and are described in the legacy section below.

Each request opens its own channel visible to the requester, the staff role
and up to five invited participants. Staff manage it from the channel or the
queue: priority, internal notes, transfer to another member holding the
staff role, renaming, inviting or removing participants, and saved answers
from published FAQ articles. Notes are stored separately, never posted in
the channel and never included in any transcript. The requester can never
use staff actions, even when holding the staff role.

Closing leaves the requester and invited participants read-only. Only a
staff member other than the requester can reopen a closed ticket; reopening
restores write access. Archiving removes participant access. Each transition
updates the channel permissions step by step and is never reported before its
writes are confirmed. Interrupted or unknown outcomes keep a durable pending
marker, explain the manual check and are never retried blindly; `/ticket`
shows preparation, recovery and export status at any time, and staff can
retry a failed permission update from there.

Automatic removal is off by default and applies only to tickets opened after
the owner explicitly chooses one hour, one day or seven days in the private
channel setup. It also requires text export and a separate archive category.
The clock starts on confirmed close; staff reopening or manual archiving
cancels it. At the deadline the bot revalidates the owner, frozen
configuration and exact channel rules, archives the ticket, verifies the text
export receipt and compares the complete history again before deleting the
source channel. Changed history, a confirmed owner change or an approved-policy
mismatch disarms the schedule. When deletion cannot be verified safely, the
source remains in place; temporary deletion-evidence failures defer a later
bounded attempt. A Matador rate limit during channel deletion consumes one of
three durable automatic attempts; when those are exhausted the schedule stops
and the ticket status carries manual-cleanup guidance. If Matador reports the
recorded source channel as already absent, the cleanup is recorded as complete
because the intended end state has been reached. Existing tickets and legacy
desk conversations are never deleted automatically.

Archiving keeps the private channel in place. With an archive category
configured, the bot also creates one private archive entry channel for the
staff role: it is a record, not a move. When text export is enabled, staff
can export a plain transcript to the verified archive entry. Without a
separate archive destination the export goes to the archived channel itself
and deletion is never offered. The bot stores a copy of the exported text in
its own database, which is kept even after a deletion. The transcript
is bounded (at most twenty pages, one thousand messages, one MiB), requires
a complete and consistent history and contains authors and text only.
Attachments are never copied or exported. Nothing is sent unless the
destination rules match the expected private staff archive immediately
before upload. The export receipt is recorded and the transcript stays in
the archive channel, so the staff role reservation is retained even if the
source channel is later removed.

Manual deletion remains explicit and admin-only. It requires a successful
export to a distinct verified archive entry, and the source channel's live
history must still match the export byte for byte. The bot never retries an
unconfirmed deletion and fails closed with manual-cleanup guidance whenever
verification is impossible. Deletion is permanent and attachments are not
part of the export.

### Work with requests (legacy desk)


Use the panel or `/ticket` to start a private conversation. Subjects are
limited to 64 characters and messages to 800. Forms and confirmations
expire after five minutes. Each requester can have one open ticket per
category per server. Selecting the same category opens the existing case.
Pausing intake blocks new tickets and reopening but not ongoing replies.

In **Staff queue**, use **Queue overview** to see all open tickets,
those awaiting staff, unassigned tickets, your assignments and urgent
requests. Counts overlap: an urgent ticket may also be unassigned. Select
a group to open its list. The archive starts unfiltered and never includes
open cases. Claim before responding. Only the requester and assigned operator
can reply. Use **Staff tools** for priority and internal notes. Notes are
stored separately and are never included in the requester transcript.
Closing requires confirmation. The requester can rate a closed ticket.
Reopening clears the assignment and rating but keeps the conversation.

Check `/ticket` or **Refresh** for updates. **Notifications** opts into
generic DMs without names, subjects or ticket text. Staff alerts go to
opted-in explicit admins and delegated operators, not inferred owners.
Alerts are best effort, limited to one attempt per recipient per server
per minute. There is no catch-up after restart. The database retains
ticket content, notes, ratings and identifiers, including closed tickets.
Protect the database and backups. There is no automated purge.

### Moderation and filters

`/warn` records a warning after review, not a kick or ban. The member must
be visible in this server and cannot be the moderator or the known owner.
Use `/warnings` to read your own history, including revoked warnings. Staff
can select a member to review and revoke warnings. There is no DM delivery.

`/kick` and `/ban` require a known member; `/unban` accepts a person ID.
Only a configured administrator who is also the observed owner may confirm,
with the appropriate current Matador permission. The review lasts 30 seconds.
The log under `/mod` records the private reason and whether the API
confirmed the action. Verify uncertain results in Matador before retrying.

`/automod` needs both configuration access and a current `MANAGE_SERVER` or
`ADMINISTRATOR` mask. Editable fields include boolean `links` and `invites`,
plain string arrays for `words` (add or remove one phrase at a time) and
unsigned `mentions` (set to 1 through 100). Unsupported shapes and exemptions
are left alone. The bot re-reads the native policy, refuses a changed target,
merges the reviewed field into the latest policy and reads back the result.
The API replaces the whole policy without a conditional write. Avoid edits
from another client while confirming. Matador enforces the rules; Quesadilla
does not collect message content for a second scanner.

## Server language

Choose **Language** on the initial `/setup` screen or in `/config`.
Choose **English**, **Italiano**, **Español**, **日本語**, **简体中文**,
**हिन्दी**, **Русский** or **Українська**. The selected language applies
immediately to replies and new templates across this server. **Back**
leaves it unchanged. To switch back, reopen the same section and select
the native name. Changing languages does not edit earlier public panels.
English is the
default for unconfigured servers, direct messages and unavailable language
lookups. Slash command names and catalog descriptions stay global. Saved
messages, draft content, channel names and user-entered text are not translated.
Back up the database before starting 2.11.0. Migration 0011 copies the
existing server preferences into a table that accepts all eight codes.

## Server icons

Choose **Save & add icons** to install after a successful save. If the
upload fails, greetings remain saved. **Maybe later** leads to **Save
greetings**, which never uploads anything. To add icons without editing
greetings, choose **Icons** in `/setup` or **Server icons** in
`/config`, then **Install icons**. **Check progress** reads the existing job.

The pack includes `q_happy`, `q_wink`, `q_home`, `q_check`, `q_settings`,
`q_ping`, `q_info`, `q_channel`, `q_notice`, `q_edit`, `q_roles`,
`q_shield`, `q_ticket`, `q_book` and `q_archive`. The bot uses
exact matching names from the current server snapshot, including manually
installed emoji. A server controls what those names look like. Unknown or
missing names leave labels intact, without placeholder codes.
Nothing runs on join or reconnect. Allow only administrators you trust to
add emoji. Matador ultimately decides whether the bot can create them.

This is experimental. The [community report](https://github.com/Bjarnos/matador-chat/blob/3527611ab97444f779de44cda46fc26a114df3d5/analysis/api_reference.txt#L1037-L1045)
describes an empty creation response. We do not infer emoji IDs, ownership,
or available slots. A missing emoji list blocks new
uploads. Names in the latest server snapshot are skipped, including case
variants. That snapshot can lag behind a concurrent change.

`server_icons` stores the server ID, pack name and submission state. A
successful create is recorded, not proof the emoji is still present. A
definite refusal allows a new attempt from **Review icons**. After a permission
or rate-limit refusal, Quesadilla reuses the upload for that server and name.
A lost response
or crash during creation leaves a pending record to prevent duplicate
requests. Check the server before resolving such a record. If you remove
an emoji manually, Quesadilla won't automatically recreate it. This build
does not delete emoji or change the bot profile.

## One panel, two independent messages

Set `MATADOR_CONFIG_ADMINS=123:456,123:789` to give two people access on server `123`.
Use real Matador IDs in private configuration only. The command picker may
also show `/config` to other people. Quesadilla checks every interaction,
including form submissions, against the configured server and person.
Publishers do not automatically become administrators.

Open `/config` in a server channel. For example, from a staff channel, choose
**Welcome**, then **Channel**, then **#lobby** and **Enable**. Set Goodbye
separately. The list includes the current channel and named text and
announcement channels visible to the bot in that server, 25 per page.
Assign only people trusted to see those names and direct messages there.
The panel stays in the original channel. Saving a text edit preserves the
destination. Saving does not send a test post or verify posting rights.

If no other channels are listed, open `/config` in the destination channel.
Use **Move here** for an active greeting or **Channel** and **This channel**
for a paused one. A channel that disappears before confirmation cannot be
selected from another channel. Check the cache budget and reopen the panel.

### Experimental owner mode

`MATADOR_CONFIG_ADMINS=owner` replaces the explicit list across servers.
Each interaction must include a top-level decimal `permissions` string
with the administrator bit set. The actor must also match `owner_id` in
the current server and the interaction channel must be listed there.
No cache entry, role, button ID or registration mask grants access alone.
The live availability and meaning of this mask are not established. Use
explicit assignments until verified. Owner mode processes membership events
for all connected servers and can resume previously enabled greetings.

## Write a message

Example title: `Welcome to the workshop!`

Example body: `Start with the pinned guide. Tell us what you're making when you're ready.`

Enter a single-line title (1-80 characters) and a body (1-800 characters).
The native editor replaces both fields. `{user_id}` and `{server_id}` insert
decimal IDs. `{username}` and `{server_name}` insert names from gateway
observations. For instance, `Hi {username}, welcome to {server_name}!`.
The private preview uses the administrator as the sample person.
An ID-only departure can use the last name seen in this server before
removal. Without a name, the corresponding ID is shown. Names are bounded
to 64 characters, cannot inject mentions, and are not expanded recursively.
Expanded titles and bodies are capped at 200 and 1500 characters.
Quesadilla rejects `@`, unknown placeholders and control
characters other than line breaks in the body. It disables automatic link
previews. The served text can still include links, so choose admins carefully.

| Style | Public message |
| --- | --- |
| Signature | An illustrated card when the corresponding picture key is available, otherwise a neutral card. |
| Mono | A neutral card with no picture. |
| Plain | Title and body on separate lines. |

### Pictures

Use **Image** in the preview, then confirm the draft. A key or a link like
`https://matador.chat/api/v1/media/example` selects a custom picture for
this server and greeting. The bot extracts the media name without fetching
the URL. `none` clears the custom picture and switches to a neutral card.
`default` clears the override and restores the installation's Signature
style. If there is no picture, the style switch skips the duplicate card.

The operator can [install artwork or upload a file](../README.md#card-images).
Only PNG, JPEG, WebP and GIF files up to 25,000,000 bytes are accepted locally.
Matador may enforce smaller limits. The operator can override the installed
keys with `MATADOR_WELCOME_PICTURE` and `MATADOR_GOODBYE_PICTURE` (letters,
digits, hyphens, underscores and dots, up to 256 characters). These values
are media names, not file paths. A key passing syntax validation does not
guarantee Matador can display the image.

## Storage and recovery

Only listeners with administrators configured open the database. On first
start, the bot runs the embedded [migrations](../migrations).
Back up existing storage before an upgrade. The default SQLite file is in
the working directory. Keep that directory stable and writable. Give each
bot application and environment its own database. For multiple hosts, use
one dedicated PostgreSQL database with `sslmode=verify-full` and a trusted
certificate. Run one listener per shard, never two owners of the same shard.

The database stores server ID, event kind, destination channel, title,
body, style, optional picture key, activation state and revision. It does not store a member
history. In explicit mode, removing the last administrator of a server stops delivery there
after restart but preserves the settings. Pause first if re-enabling access
should not resume old greetings. Remove picture and database variables too
when disabling the module entirely.

| Symptom | What to check |
| --- | --- |
| Panel out of date | Open `/config` again. Each step lasts five minutes. Another panel, a restart or a newer saved revision can invalidate it. |
| Save result unclear | Reopen the panel and check the current state. A write may have committed even if its response timed out. |
| Settings unavailable | Check file permissions, free space, database connectivity and migration permissions. `--check` does not connect. |
| No greeting | Check the server's admin assignments, activation, channel, posting rights and listener logs. Try Mono to isolate a bad picture key. |
| Missed events | Inspect `observer_full`, `observer_closed` and greeting warnings. This is a best-effort listener, not a durable message queue. No catch-up on READY. |
