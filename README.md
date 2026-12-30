![Quesadilla](assets/brand/banner.png)

[![AI-assisted development](docs/ai-assisted.svg)](CONTRIBUTING.md#ai-assisted-development)

Quesadilla is a [Matador](https://matador.chat) bot built with [Torero](https://crates.io/crates/torero), the unofficial Rust SDK. Manage private support requests, moderate messages and set up greetings and announcements.

**[Website](https://hydr46605.github.io/Quesadilla/en/) · [Commands](https://hydr46605.github.io/Quesadilla/en/commands/) · [First steps](https://hydr46605.github.io/Quesadilla/en/#guide) · [Italiano](https://hydr46605.github.io/Quesadilla/)**

**[Run the bot](#run-the-bot) · [Post a notice](#post-a-notice) · [Add a command](#add-a-command) · [Configure](#configuration) · [Verify](#verification)**

Run the standalone executable with a bot token. Basic tools and games need no database. Configuring server admins enables SQLite or PostgreSQL for greetings, roles, support, moderation and backups. Building your own bot? Start with the [fork guide](CONTRIBUTING.md#start-a-fork) or [follow a ping](#follow-a-ping).

## Run the bot

> [!IMPORTANT]
> **Only `--register` replaces the entire command list** in the selected scope. Use a dedicated application. Set `MATADOR_COMMAND_SERVER_ID` to a test server for your first installation. Without it, registration is global. Starting without arguments answers interactions without changing the catalog.

### Choose a build

**Standalone:** Download the [latest release](https://github.com/Hydr46605/Quesadilla/releases/latest) for Windows x64, Linux x64 or Apple Silicon. [Verify the checksum](#verification), extract the archive and check `quesadilla --version` in the extracted directory. Rust is not required.

**Upgrading from 1.x:** Keep your `.env`. If your commands are already installed and unchanged, simply restart. If your deployment script relied on startup to install commands, add a separate `--register` step before starting listeners. An interrupted registration may have reached Matador. Verify the catalog before proceeding.

**From source:** Use stable Rust from the Quesadilla root. Cargo downloads the pinned [Torero 1.12.0](https://crates.io/crates/torero/1.12.0) SDK. Neither command needs a token or a second checkout.

```sh
cargo build --locked
cargo run --locked -- --commands
```

### Connect to Matador

1. Create an application in the [developer portal](https://matador.chat/developers). Open **Bot** to issue a token. Use the app's invite link to add it to your test server.
2. If you have no `.env` yet, copy [`.env.example`](.env.example) to `.env` in the directory where you will run Quesadilla. Keep this file private.
3. Set `MATADOR_TOKEN` in `.env` or the process environment. Set the development server ID before starting. The built-in commands use interactions and do not require access to everyone's message content.
4. Check the registration plan with `--check`. To test authentication and gateway access without registering commands, run `--probe`. Use the same working directory throughout.
5. For a new installation, register the catalog once. On subsequent starts, skip that step.

| Build | Check locally | Register once | Listen |
| --- | --- | --- | --- |
| Windows archive | `.\quesadilla.exe --check` | `.\quesadilla.exe --register` | `.\quesadilla.exe --listen` |
| Linux or macOS archive | `./quesadilla --check` | `./quesadilla --register` | `./quesadilla --listen` |
| Source | `cargo run --locked -- --check` | `cargo run --locked -- --register` | `cargo run --locked -- --listen` |

Wait for `gateway is ready`, then send `/help` in Matador. Choose **Status** for a private check or use `/ping` for a public one. Stop with Ctrl+C. On Unix, SIGTERM also starts a graceful shutdown.

### Choose a startup mode

| Goal | Arguments | Changes on Matador |
| --- | --- | --- |
| First installation or changed definitions | `--register` | Replace the selected catalog once, optionally prune, then exit. |
| Start or restart a shard | No arguments or `--listen` | Answer interactions, including authorized posts. Never replace or delete commands, even if cleanup is enabled. |
| Check connectivity only | `--probe` | Verify identity and wait for `READY`. No registration or replies. |

For example, `cargo run --locked` starts a listener from source. Run a single registration job per catalog, then start one listener per shard. Reconnecting never repeats registration.

`--check` validates local settings, not credentials or installation. `--commands` prints the registration JSON without publisher IDs. `--version` and `--help` work without configuration. These four flags stay offline.

`--probe` contacts only `https://matador.chat`. It reads the bot identity, connects until `READY` and disconnects. The bot may appear online briefly. It does not register commands or send messages. See [what the probe verifies](docs/verification.md).

### Try the commands

| Command | What happens |
| --- | --- |
| `/help` | Opens a private guide. Assigned admins get Start setup and Server settings. Publishers get Draft notice. |
| `/setup` | Configure greetings, roles, role panels, recurring posts, bot updates, verification, moderation, ticket channels, FAQ, layouts, icons or language. Authorized publishers can also start an announcement. |
| `/roles` | Review and join or leave an optional role on your own account. |
| `/faq` | Read published answers or search by keyword. Assigned ticket operators can reuse an answer after review. |
| `/template` | Preview a public `discord.new` template. The configured owner can create missing resources in batches. |
| `/backup` | Save a server layout or review missing items from one of the five latest snapshots. |
| `/id` | Privately display your ID and the available channel and server IDs. |
| `/server` | Show configured admins the visible channel, role and emoji counts. |
| `/channel` | Check the current channel and the message permissions Matador supplied. |
| `/member` | Show your server profile. Configured admins can select another member. |
| `/permissions` | Compare your interaction flags with visible bot roles, without testing writes. |
| `/verify` | Read a private image code. Owners can select a dedicated role and publish a verification panel. |
| `/guard` | Review join protection, lockdown status and the private security log. Owners can route event summaries to selected channels. |
| `/access` | View the server's role-to-action graph. The owner can edit grants with `role:`. |
| `/mass` | Review up to ten member IDs for a single role change, kick, ban or unban. |
| `/lockdown` | Review a change to the base role or restore its saved permissions. |
| `/roll` | Roll a die privately. Default: six sides. Range: 2 to 1000. |
| `/choose` | Pick from 2 to 10 comma-separated alternatives. |
| `/flip` | Toss a coin privately. Choose **Flip again** to update the result. |
| `/rps` | Play rock, paper, scissors with the bot. Pick another move for a new round. |
| `/teams` | Try `/teams names:Ada, Bo, Cam, Di, Eli count:2`. The two teams will have three and two players. |
| `/clear` | Review and delete up to 10 recent messages. No setup. See [permissions and limits](docs/greetings.md#utility). |
| `/mod` | Open the staff panel for warnings, filters and the action log. |
| `/kick`, `/ban`, `/unban` | Review a removal, ban or ban reversal with a private reason. Configured server owner only. |
| `/warn` | Review a private warning for a known member before issuing it. |
| `/warnings` | Read your own record. Staff can select a member and revoke warnings. |
| `/automod` | Review native filters and change supported settings after confirmation. |
| `/ticket` | Open a private channel or desk conversation, check preparation and export status, or manage the staff queue. |
| `/ping` | Shows uptime in a public card. Refresh updates that message in place. |
| `/about` | Opens a private version card with a shortcut to Help. |
| `/lastfm` | Check a public profile's listening history privately. Requires a [Last.fm API key](#lastfm). |
| `/announce` | Opens a draft form for the configured publisher. Disabled by default. |
| `/config` | Edit messages, icons, language, moderation and ticket intake. |

`/id`, `/channel`, `/member`, `/permissions`, `/roll`, `/choose`, `/flip`, `/rps`, `/teams` and `/clear` do not require storage.
The server settings group enables roles, FAQ, layouts, the ticket desk, warning records, AutoMod
and `/server`. **Configuration admins can read all tickets and warnings
for their server.** Ticket operators can see the full desk but do not gain
configuration or moderation access. Review those grants and back up the database before an
upgrade. See [support, privacy and moderation](docs/greetings.md#support-and-moderation).

**Two different backups:** `/backup` is a structural snapshot inside the
database, not disaster recovery. `quesadilla --backup-sqlite DIR` makes a
verified offline copy of the configured SQLite database, including private
ticket content. See [onboarding and backups](docs/greetings.md#server-layouts)
for the import limits, storage requirements and recovery procedure.

The `/showcase` developer demo is off by default. An existing registration does not change automatically. Check `--commands` before updating it, or the client may still offer a retired command. Never register just to restart the bot.

## Last.fm

Set `MATADOR_CONFIG_ADMINS` and `LASTFM_API_KEY` in the bot's working directory
or environment. Get a key from [Last.fm](https://www.last.fm/api/account/create)
and review its [API terms](https://www.last.fm/api/tos). Do not supply an
account password or shared secret. Check `--commands`, register once and
restart the listener. Without a key the command is omitted.

1. Run `/lastfm user:NAME` to preview the current track, up to five recent
   entries and the total scrobble count. The profile name links to Last.fm.
2. **Save for this server** remembers the username for your Matador account
   on this server. It does not verify ownership. Use `/lastfm` or **Refresh**
   to fetch fresh data. The bot does not poll, stream music or submit scrobbles.
3. **Forget profile** removes the saved association, not your Last.fm account.
   Remove it before saving a different username. A lookup sends the username
   to Last.fm, not your Matador ID. Only the association and its revision
   enter the bot database, not the listening history. Backups may contain
   earlier associations.

## Card images

Cards work without illustrations. With operator approval, run `quesadilla --upload-art` once from the bot's working directory. It sends [seventeen looping GIFs](assets/brand/EXPORTS.md) and a static icon preview to the configured Matador origin, skipping keys already in `.quesadilla-art/`. It never installs server emoji. Restart the listener in the same directory. Keep a separate working directory for each bot and origin.

The installer skips existing keys. To update one scene or use its still PNG, run `quesadilla --upload-image FILE` and set the corresponding picture variable for the listener. This keeps the previous key available if you want to switch back.

To use your own picture, run `quesadilla --upload-image "workshop.png"` and paste the returned key into **Image** on a greeting or announcement preview. The form also accepts Matador media links, not general web URLs or local paths. The native form has no file picker. Uploads store media remotely even if you discard the draft later. Neither command updates the profile, posts a message or registers commands.

### Bot profile

![Quesadilla and a friend watching the moon rise over the lake](assets/brand/moonrise.gif)

The [animated avatar](assets/brand/avatar.gif) and the profile banner are
separate from server icons and card pictures. Use your own artwork for a
fork. Upload each file once with `--upload-image FILE`, then use its returned
key with `--set-avatar KEY` or `--set-banner KEY`. `--set-status "Your text"`
changes the custom status, not online presence. Each operation checks the
profile before and after the change. Starting a listener never edits it.
Clients may pause GIFs according to their motion preferences.

## Server greetings

As the server owner, use **/setup → Log channels** to choose which events
go to each staff channel. To [gate the community](docs/guard.md#verification),
leave the entrance public in Matador and restrict community channels to
`Member`. Open **/setup → Verification**, review the role's permissions,
then publish the panel in `#verification`. The bot assigns the approved role
after a private challenge. It does not rewrite channel rules.

For [first-run setup, member verification and staff permissions](docs/guard.md),
start on a test server. Existing private installations keep their access lists.
The optional `public` mode still needs live validation of Matador's interaction
mask. Neither invite links nor role snapshots prove access.

Set `MATADOR_CONFIG_ADMINS=123:456` with your server and person IDs. Use `--commands` and `--check` to inspect the setup offline. Register once when adding or removing `/config` or `/setup`, then start a listener with the same settings. Installation does not enable greetings or create emoji.

Open `/setup` or choose **Start setup** in `/help`. [Language](docs/greetings.md#server-language) changes bot replies for everyone on the server: English, Italiano, Español, 日本語, 简体中文, हिन्दी, Русский or Українська. Saved text stays as written.

Choose **Auto messages**, then select one or both greetings. Pick a channel for each, edit the previews and continue to the [optional icon break](docs/greetings.md#server-icons). Review the cards together before saving. To make a quick change later:

1. Open `/config` in a server channel. Choose **Welcome** or **Goodbye**, then **Channel** to select a destination in that server.
2. **Edit text** replaces the title and message. **Image** accepts a media key, `default` or `none`. **Next style** cycles through the available card and plain text formats.
3. Review the destination and private preview. Confirm with **Enable**, **Enable here** or **Save changes**. **Back** discards the draft.
4. To move an active greeting, choose a new channel and save. **Move here** saves directly to the channel where you opened the panel. **Pause** stops delivery without deleting the saved text.

See [templates, picture keys, storage and troubleshooting](docs/greetings.md). If the channel list is unavailable, explicitly assigned admins can open `/config` directly in the destination channel.

## Post a notice

1. Set `MATADOR_ANNOUNCERS=123:456` in `.env`, replacing `123` with your server ID and `456` with the publisher's person ID. For another server, append a comma and another pair. The bot accepts one publisher per server.
2. Run `--check`, then `--register` and restart listeners to enable `/announce`. Other people may see it, but only the specified publisher can use it. When disabling the command, register again to remove it from the picker.
3. In the destination channel, run `/announce`. Enter a title such as `Library hours` and a message such as `The library stays open until 8 pm on Thursday.` Use up to 80 characters for the title and 1,000 for the message. Leave out `@` to avoid notifications.
4. Choose **Image** to add a picture if needed. Check the latest private preview and choose **Post here** or **Discard**. Each step expires after five minutes. Starting another draft in the same server replaces the previous one.

Drafts live in memory. A restart clears them. Confirmation consumes a draft before the network request, so if the answer fails, check the channel before starting again. The bot never retries publication automatically.

## Follow a ping

```mermaid
sequenceDiagram
    participant M as Matador
    participant Q as Quesadilla
    participant T as Torero
    Q->>T: Bind /ping and start the bot
    M-->>T: READY over WebSocket
    M-->>T: INTERACTION /ping
    T->>Q: Run the chat handler
    Q-->>T: Public uptime card with Refresh
    T->>M: POST one interaction answer
```

[Quesadilla](src/app/bot.rs) passes the [command router](src/app/commands/mod.rs) to Torero's `Bot`. By default, eight workers share a queue of 64. The [ping handler](src/app/commands/ping.rs) returns a `Reply`. Torero sends it back to Matador.

Matador allows five seconds. Quesadilla budgets 4.5 seconds locally, including queue time, and reserves the final second for the answer. It cancels late handlers and never retries the first answer. [The runtime test](tests/runtime.rs) exercises this route with a local gateway and HTTP server.

## Add a command

This example binds `/hello` to a private reply. `cargo test` compiles and runs it without a token.

```rust
use torero::{Reply, Result, Router};

fn main() -> Result<()> {
    let mut router = Router::new();
    router.chat("hello", "Send a private greeting", |_| async {
        Ok(Reply::private_message("Hello from Quesadilla!"))
    })?;
    assert_eq!(router.commands()[0].name(), "hello");
    Ok(())
}
```

This standalone example only exercises a router. To ship the command, add it to `build` in [the bot router](src/app/commands/mod.rs) before `Ok(router)`, not to `main`. Use `languages.wrap` like [About](src/app/commands/about.rs), then document the command in [Help](src/app/commands/help.rs). For storage-backed commands, follow [the two registration paths](CONTRIBUTING.md#choose-a-command-path).

For options and buttons, follow `/teams` and `/rps` from [registration](src/app/utility.rs) to [the handlers](src/app/utility/games.rs) and [routing tests](src/app/greetings/support_tests.rs). Inspect `cargo run --locked -- --commands` before any explicit registration. Do not run `--register` as a test.

## Configuration

The process environment overrides `.env`. Only the working directory's `.env` is read, as UTF-8, up to 64 KiB. Omit unused settings rather than leaving empty values.

| Variable | Meaning |
| --- | --- |
| `MATADOR_TOKEN` | Required to start or check. Use a bot token, never a user session. |
| `MATADOR_URL` | Defaults to `https://matador.chat`. Use a trusted HTTPS origin without a path, query, fragment or credentials. HTTP is for loopback tests only. |
| `MATADOR_COMMAND_SERVER_ID` | Decimal server ID for development. Omit for global registration. Replaces `MATADOR_TEST_SERVER_ID`. |
| `MATADOR_SHOWCASE_NEEDS` | Nonzero decimal Matador permission mask to enable the `/showcase` demo. Zero or omitted disables it. Never infer permissions from another platform. |
| `MATADOR_HELP_PICTURE`, `MATADOR_PING_PICTURE` | Existing Matador media keys for the guide and uptime card, independent of server settings. |
| `MATADOR_ANNOUNCERS` | Up to 128 comma-separated `server_id:person_id` pairs. No spaces or duplicate servers. Omit to disable `/announce`. |
| `MATADOR_CONFIG_ADMINS` | Up to 256 distinct `server_id:person_id` pairs without spaces. Experimental alternatives: `owner`, `public`, or `public,123:456` to keep explicit assignments alongside owner onboarding. |
| `MATADOR_ARRIVAL_PICTURE`, `MATADOR_GUARD_PICTURE` | Optional media keys for first-run setup and verification. `--upload-art` installs missing images. |
| `QUESADILLA_DATABASE_URL` | Defaults to `sqlite://quesadilla.sqlite3?mode=rwc` when administrators are configured. Use a dedicated PostgreSQL database across machines. |
| `MATADOR_WELCOME_PICTURE`, `MATADOR_GOODBYE_PICTURE` | Optional Matador media keys for the two Signature cards. No file uploads at startup. |
| `MATADOR_ICONS_PICTURE` | Optional media key for the preview in `/setup`, not an emoji identifier. |
| `LASTFM_API_KEY` | Optional 32-character hexadecimal API key for `/lastfm`. Keep it private. |
| `MATADOR_TICKET_PICTURE`, `MATADOR_ROLES_PICTURE`, `MATADOR_MODERATION_PICTURE`, `MATADOR_FAQ_PICTURE`, `MATADOR_BACKUP_PICTURE` | Media keys for the support panel, role picker, moderation, FAQ and server layouts. |
| `MATADOR_SETUP_PICTURE`, `MATADOR_TEA_PICTURE`, `MATADOR_HOME_PICTURE` | Optional media keys for the greeting plan, icon break and completion. |
| `MATADOR_CHANNEL_PICTURE`, `MATADOR_SETTINGS_PICTURE`, `MATADOR_TOOLS_PICTURE` | Optional media keys for channel selection, setup/settings and Utility. |
| `MATADOR_GATEWAY_SHARD` | Zero-based `index,count`, e.g. `0,4`. Run one process per shard. Direct messages go to shard zero. |
| `MATADOR_WORKERS` | Concurrent interaction handlers per shard: 1 to 64, default 8. |
| `MATADOR_QUEUE_CAPACITY` | Pending interactions per shard: 1 to 1024, default 64. Queue time counts against the deadline. |
| `MATADOR_CACHE_ENTRIES` | Per-shard metadata budget, 1 to 100000 entries, not bytes. Defaults to 100000. |
| `MATADOR_DELETE_SERVER_SCOPED_COMMANDS` | Defaults to `false`. Setting `true` in global mode **deletes all server-scoped command rows** after registration. Turn it off after migration. |

`needs` controls command visibility. It grants no bot permissions and does not authorize actions on buttons or forms. Never use the server cache for authorization. See [runtime diagnostics](docs/architecture/README.md#runtime-diagnostics) for the data retained and how to interpret the counters.

## Verification

Install `rustfmt`, `clippy` and `cargo-audit` for development. Tests use loopback servers and synthetic inputs. They never require a real bot token.

```sh
python locales/check.py
cargo fmt --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo test --locked
cargo build --locked
cargo audit --deny warnings
```

[Validation](.github/workflows/validate.yml) also checks workflows with actionlint and zizmor. The [release workflow](.github/workflows/release.yml) builds Windows x64, Linux x64 and macOS arm64 archives when a `vMAJOR.MINOR.PATCH` tag matches both the manifest and changelog.

To verify a download, put the archive and its `.sha256` file in the same directory. Replace `<archive>` with the full filename, including `.zip` or `.tar.gz`.

| System | Check before extracting |
| --- | --- |
| Windows (PowerShell) | Compare `Get-FileHash -Algorithm SHA256 <archive>` with the hash in `<archive>.sha256`. |
| Linux | `sha256sum -c <archive>.sha256` |
| macOS | `shasum -a 256 -c <archive>.sha256` |

## Project resources

Read the [architecture guide](docs/architecture/README.md) and [Matador contract notes](docs/matador.md) before extending the bot. See [Contributing](CONTRIBUTING.md), [Security](SECURITY.md) and the [Changelog](CHANGELOG.md).

The [MIT license](LICENSE) covers code and documentation. The [brand notice](assets/brand/NOTICE.md) covers the name and artwork separately.
