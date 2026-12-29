# Server greetings

## Guided setup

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

## Utility

When server settings are configured, `/id` returns available IDs privately
and `/server` shows administrators what the gateway reported. Unknown
counts do not mean zero. Back up the database before migration 0005.

`/clear` is off for every server by default. A configured admin can switch
it on or off in `/setup` > **Utility**. Enabling it does not delete messages.
The caller must also have current `MANAGE_MESSAGES` and `READ_HISTORY`
bits or `ADMINISTRATOR` on the command and button. If Matador omits them,
cleanup cannot run. The bot needs history, pin and deletion access.

`/clear count:5` examines the five highest numeric IDs on the latest page
in this text channel, assuming newer messages have higher IDs. Pinned
messages are excluded without backfilling. Review the exact IDs privately.
One selection per server/channel is valid for 30 seconds, for its author
only. A new selection, policy change or restart invalidates it. Confirmation
rechecks pins and never selects additional messages. Deletion is sequential,
not atomic. A pin added after the last check cannot be protected by an
atomic condition. Stop on the first uncertain result or deadline and check
the channel before trying again. There is no undo.

## Server language

Choose **Language** on the initial `/setup` screen or in `/config`.
Selecting **Italiano** or **English** changes bot replies and new templates
for the entire server immediately. **Cancel** discards greeting drafts,
not this language setting. Use **Lingua** to switch back. English is the
default for unconfigured servers, direct messages and unavailable language
lookups. Slash command names and catalog descriptions stay global. Saved
messages, draft content, channel names and user-entered text are not translated.
Back up the database before starting 2.6.0: migration 0004 adds `server_language`.

## Server icons

Choose **Save & add icons** to install after a successful save. If the
upload fails, greetings remain saved. **Maybe later** leads to **Save
greetings**, which never uploads anything. To add icons without editing
greetings, choose **Icons** in `/setup` or **Server icons** in
`/config`, then **Install icons**. **Check progress** reads the existing job.

The pack includes `q_happy`, `q_wink`, `q_home`, `q_check`, `q_settings`,
`q_ping`, `q_info`, `q_channel`, `q_notice` and `q_edit`. The bot uses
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
definite refusal allows a new attempt from **Icons only**. A lost response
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
