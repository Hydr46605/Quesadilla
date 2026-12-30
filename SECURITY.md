# Security

## Reporting a problem

Use **Security > Report a vulnerability** on GitHub if available. Otherwise contact the repository maintainer privately through an existing trusted channel. If neither is available, request a private reporting channel without including details in the request. Do not post sensitive reports in issues, discussions or pull requests.

Include the affected version, operating system, expected behavior and a minimal example with synthetic values. Remove credentials, interaction URLs, server and person IDs, raw events and local paths. Do not send `.env`, a memory dump or the contents of `.git`.

If a bot token may have leaked, stop the bot and replace the token in the Matador developer portal. Update the local secret and run `--check` before reconnecting. Removing a token from a file does not revoke it.

## Operating the bot

- Start from a trusted working directory. Quesadilla reads `.env` there. Keep it readable only by the account running the bot. A custom `MATADOR_URL` receives bot credentials during normal operation.
- Prefer a dedicated application with minimal portal permissions. Only `--register` replaces the entire command list in the selected scope. Keep migration cleanup off except during an intentional global migration.
- With no arguments or `--listen`, the bot answers commands and can post approved announcements and configured greetings. Only `--probe` checks connectivity without dispatching interactions.
- `MATADOR_CONFIG_ADMINS` grants access to edit public greeting text and select the current channel as its destination. It is independent of publisher access. Restart every listener after changing assignments. Removing access does not erase saved settings.
- Keep `QUESADILLA_DATABASE_URL`, database files and backups private. Use a dedicated database per application and environment. Restrict file permissions for SQLite and verify server certificates for remote PostgreSQL. Do not place secrets in greetings. Membership IDs are held briefly in memory for duplicate suppression and can appear in messages if the template requests them.
- Treat `LASTFM_API_KEY` as a credential. Last.fm lookups send the key and public username over HTTPS, so exclude request URLs from proxy logs. Saved listening preferences link a server and member to a username, not a verified identity. Database backups may retain removed preferences.
- Leave `MATADOR_CACHE_ENTRIES` unset unless you need server metadata in memory. The cache clears on disconnect. Its entries and role evidence never authorize actions.
- Give `MATADOR_ANNOUNCERS` only to trusted publishers. Removing access requires changing the configuration and restarting every affected process. The server list and `needs` do not grant publishing rights.
- Drafts stay in process memory until consumed, replaced, cleared after expiry on a later authorized interaction, or dropped on shutdown. Matador handles form submissions, private previews and posted messages. The bot cannot control Matador's retention policy.
- Verify archive checksums. A matching checksum detects a corrupt download; it is not a signature from an independent authority.

## Before changing repository visibility

Check author, committer and tagger emails across all refs, not just the current Git configuration. Use a verified GitHub `noreply` address for future commits if you want to keep a personal email private. Changing that setting does not rewrite old objects. Check workflow logs, release attachments and generated metadata separately. Publish only approved archives, never a working directory or local Git backup.
