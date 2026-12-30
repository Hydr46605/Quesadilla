# First Steps and Guard

## Before enabling a server

Use a dedicated test application and database. Back up an existing installation
before running the new listener. Compare `--commands` with the installed
catalog. Only `--register` replaces it. `--upload-art` adds missing artwork,
including the porch and the guard. Restart after uploading. Without artwork,
the panels still work; image verification itself needs media uploads.

| `MATADOR_CONFIG_ADMINS` | Access |
| --- | --- |
| Omitted | No storage, setup or Guard. Basic tools and authorized `/clear` still work. |
| `123:456,123:789` | Private installation. Only these server/person pairs administer settings. |
| `owner` | Legacy experimental owner policy. No first-visit wizard. |
| `public` | Experimental owner policy plus first-visit setup. No per-server IDs required. |
| `public,123:456` | Same, preserving the explicit grant on server `123`. |

These are example IDs. An explicit pair is a trusted operator assignment
with access to private tickets and warnings. Do not add ordinary moderators
to that list just to permit one action.

Owner onboarding requires server, person and channel IDs, an Administrator
bit on the **current interaction**, matching `owner_id` and a channel in
that server. Missing or contradictory evidence blocks access. An explicit
pair still works without the mask for ordinary configuration. The public
Matador guide does not guarantee the mask on commands, buttons or forms.
Keep production on explicit pairs until verified in your installation.
`public` also resumes existing server data across connected servers.

On the first `/setup`, select the server language, choose shortcuts and
review their requirements. The language and checklist survive restart.
Existing configured servers open the usual hub. **Checklist** reopens the
summary. Selecting a shortcut does not publish a message, install emoji or
enable a role. Unsaved drafts and confirmations remain short-lived.

`/permissions` shows the user's interaction flags. **Bot permissions**
reads listed roles in this channel. It cannot prove effective rights,
channel precedence or role hierarchy. Refresh reads the latest available
snapshot, not an HTTP permission test. The bot has one edition. Change
its role in the server instead of inviting it again. The checklist shows
one summary; **Bot permissions** opens a separate read-only view.

The listener keeps the last private navigation answer per server, channel
and member in memory for five minutes (up to 512 entries). Opening another
such page asks Matador to withdraw the previous one in the background.
The listener never scans channel history. If a withdrawal fails, the queue
fills or the listener restarts, use **Dismiss** on the old private page.

The client exposes an invite mask but does not establish the minimum
permission for emoji. Check the bot role in Matador and reopen **Review
icons** after a refusal. Never repeat an ambiguous creation manually
without checking the server first.

## Log channels

The server owner can open **Log channels** from `/setup` or `/guard`.
Pick a text channel, toggle events, then **Save changes**. Repeat for
another destination. A check mark identifies a configured channel.
**Clear selection** then **Save changes** stops delivery to that channel.
Migration 0017 starts with no destinations. No old events are replayed.

Events include member joins and departures, warnings and revocations,
kicks, bans, unbans, role adds and removals, successful and failed
verification, raid alerts and threshold changes, lockdown and restore,
and role-to-action grants and revocations. Moderation and role events
cover actions taken through Quesadilla, not all activity in Matador.

Anyone with channel access can see numeric IDs. Choose a restricted
channel and give the bot permission to post. Notifications omit reasons,
member names, ticket bodies and challenge answers. The bounded in-memory
queue sends best-effort summaries, not a durable audit trail. It skips
missing channels and stops after ownership changes until the new owner
saves the route. The private security log remains separate.

## Verification

1. Create a dedicated role in Matador below the bot's highest role. Give
   it no permission bits, channel overrides, automatic or optional rules.
   The bot needs Manage roles and visible role, member and overwrite data.
2. As owner, open **/setup > Verification**. Choose **Verification role**
   and confirm. Pick **Panel channel** and confirm the private preview
   to publish. The bot needs to post cards there. This view remembers
   the last channel confirmed via the picker. Publishing again does not
   delete a previous message. The `/verify role:` and **Publish here**
   shortcuts still work in the current channel.
3. Members choose **Verify** or use `/verify`. Enter the six characters
   from the private PNG in the native form. Case does not matter. There
   are three attempts and up to three images per two-minute window.
   Replacing the image invalidates the old code without resetting the budget.
4. If the image is inaccessible, contact staff for manual review. Do not
   post a code in chat. **Disable verification** invalidates old panels;
   it does not remove previously awarded roles. Replacing the role requires
   a new panel.

The role is a marker, **not an automatic channel gate**. Quesadilla does
not rewrite channel rules or force every visitor to pass. The challenge
discourages simple automated joins; it is not proof of identity. The bot
generates images locally and uploads them to Matador. Private replies do
not guarantee private media URLs. The answer stays in process memory,
not the database, logs, button IDs or image metadata. A restart discards
active challenges. A successful answer applies only to its originating
server, person, channel and policy revision.

## Staff graph

As the configured owner with a current Administrator flag, use `/access`
to inspect the graph. Use `/access role:` to select a staff role, choose
one action in the menu and confirm the change. Repeat to revoke. This
edits Quesadilla policy, not the role in Matador. A different observed
owner invalidates the old graph. The new owner's first edit starts a
new graph.

| Action | Native requirement |
| --- | --- |
| Setup | Manage server. Covers greetings, icons, checklist and language, not ticket staff or role administration. |
| Security log | View audit log |
| Anti-raid | Manage server |
| Lockdown | Manage server and Manage roles |
| Add role / Remove role | Manage roles, with separate grants |
| Mass kick | Kick members |
| Mass ban / Mass unban | Ban members, with separate grants |

The staff role must itself list the requirement or Administrator. The
actor must also supply the native permission or Administrator on each
interaction. A role or cached bit alone never grants access. The owner
can inspect security logs and configure anti-raid directly. Even the owner
needs a granted staff role for bulk actions and lockdown. Existing single
member moderation and `/clear` retain their own checks.

`/mass` takes an action (`add`, `remove`, `kick`, `ban`, `unban`), one to
ten comma-separated IDs, a private reason and a role only for role changes.
No wildcard or server-wide selection is supported. Review the server and
each target. Confirm within 30 seconds. Role changes are limited to lower,
unprivileged roles with no visible overrides. Unban uses absent member IDs.
The bot stops on the first refusal, changed evidence or deadline. It does
not roll back earlier successes. Inspect the individual results before
starting a new request.

## Incidents

`/guard` lets staff select 5, 10 or 20 distinct joins in 20 seconds.
Protection is off initially. Crossing the threshold pauses greetings, new
tickets and bot role grants for five minutes. It never bans anyone. It
counts observed joins, not missed events during disconnections. Existing
tickets and ordinary commands remain available. The security log records
the trigger, graph edits, verification grants, mass operations, lockdown
and single-member enforcement. It is not a copy of the Matador audit log.
Restrict access to the database: logs include IDs and moderation reasons.

`/lockdown` reviews the server's base role (server ID, position zero and
`everyone` or `@everyone`). It removes Send messages and Create invites
only. Other roles and channel rules can still allow these actions. Use
`/lockdown` again after the server update to review restoration. The bot
checks the saved restricted mask before restoring. Matador replaces the
whole permission mask without a conditional write. Avoid editing the base
role concurrently. A lost response, a changed role or missing evidence
requires manual inspection in Matador. Compare the security log's before
and after masks and restore only the intended permissions. The bot does
not replay an unknown operation.
