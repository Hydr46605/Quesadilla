# Server greetings

## One panel, two independent messages

Set `MATADOR_CONFIG_ADMINS=123:456,123:789` to give two people access on server `123`.
Use real Matador IDs in private configuration only. The command picker may
also show `/config` to other people. Quesadilla checks every interaction,
including form submissions, against the configured server and person.
Publishers do not automatically become administrators.

Open `/config` where the greeting should appear. There is no channel ID field:
the channel comes from the current server interaction. For example, enable
Welcome in your lobby and Goodbye in a staff channel. The two can share a
channel too. The bot needs permission to post there. Enabling a greeting
saves a setting, not a test post or a confirmation of delivery rights.

## Write a message

Example title: `Welcome to the workshop!`

Example body: `Start with the pinned guide. Tell us what you're making when you're ready.`

Enter a single-line title (1-80 characters) and a body (1-800 characters).
The native editor replaces both fields. `{user_id}` and `{server_id}` insert
decimal IDs. The private preview uses the administrator as the sample person.
Skip IDs for a generic message. Torero's membership events do not guarantee
display names. Quesadilla rejects `@`, unknown placeholders and control
characters other than line breaks in the body. It disables automatic link
previews. The served text can still include links, so choose admins carefully.

| Style | Public message |
| --- | --- |
| Signature | An illustrated card when the corresponding picture key is available, otherwise a neutral card. |
| Mono | A neutral card with no picture. |
| Plain | Title and body on separate lines. |

The [Welcome](../assets/brand/welcome.png) and [Goodbye](../assets/brand/goodbye.png)
artwork files are local exports. A file path does not work in Matador's
`picture` field. To use pictures, supply existing media keys through
`MATADOR_WELCOME_PICTURE` and `MATADOR_GOODBYE_PICTURE` (letters, digits,
hyphens, underscores and dots, up to 256 characters). The keys apply to
Signature cards throughout this installation. The bot never uploads art or
changes the account avatar. Without a picture, the style switch skips the
duplicate card. Existing saved styles keep their original database keys.

## Storage and recovery

Only listeners with administrators configured open the database. On first
start, the bot runs the embedded [migration](../migrations/0001_server_greetings.sql).
Back up existing storage before an upgrade. The default SQLite file is in
the working directory. Keep that directory stable and writable. Give each
bot application and environment its own database. For multiple hosts, use
one dedicated PostgreSQL database with `sslmode=verify-full` and a trusted
certificate. Run one listener per shard, never two owners of the same shard.

The database stores server ID, event kind, destination channel, title,
body, style, activation state and revision. It does not store a member
history. Removing the last administrator of a server stops delivery there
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
