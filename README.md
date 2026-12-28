![Quesadilla](assets/brand/banner.png)

[![AI-assisted development](docs/ai-assisted.svg)](CONTRIBUTING.md#ai-assisted-development)

Quesadilla is a [Matador](https://matador.chat) bot written in Rust 2024. Draft a channel announcement, check the card privately and post it with one click. If you're building your own bot, follow `/ping` from a gateway event to its HTTP answer or add a command of your own.

**[Run the bot](#run-the-bot) · [Post a notice](#post-a-notice) · [Add a command](#add-a-command) · [Configure](#configuration) · [Verify](#verification)**

The repository includes an **unofficial, bot-only client** for the [Matador API](https://matador.chat/developers/docs). No database, inbound port or personal account credentials are required.

## Run the bot

> [!IMPORTANT]
> Starting the bot **replaces the entire command list** in the selected scope. Use a dedicated application. For a first run, set `MATADOR_COMMAND_SERVER_ID` to a development server. Without it, registration is global.

### Choose a build

**Standalone:** Download the [latest release](https://github.com/Hydr46605/Quesadilla/releases/latest) for Windows x64, Linux x64 or macOS on Apple silicon. [Verify the checksum](#verification), extract the archive and open a terminal in the extracted directory. Each archive contains the executable, `.env.example` and `LICENSE`. Rust is not required.

**Upgrading from 1.0.0:** Stop the bot and replace the executable. Keep your existing `.env`. Announcements remain disabled unless you set `MATADOR_ANNOUNCERS`.

**From source:** Use a recent stable Rust toolchain, clone this repository and run these commands from its root. Neither command needs a token.

```sh
cargo build --locked
cargo run --locked -- --commands
```

### Connect to Matador

1. Create an application in the [developer portal](https://matador.chat/developers). Open **Bot** to issue a token. Use the app's invite link to add it to your test server.
2. If you have no `.env` yet, copy [`.env.example`](.env.example) to `.env` in the directory where you will run Quesadilla. Keep this file private.
3. Set `MATADOR_TOKEN` in `.env` or the process environment. Set the development server ID before starting. The built-in commands use interactions and do not require access to everyone's message content.
4. Check the registration plan with `--check`. To test authentication and gateway access without registering commands, run `--probe`. Use the same working directory throughout.

| Build | Check locally | Start |
| --- | --- | --- |
| Windows archive | `.\quesadilla.exe --check` | `.\quesadilla.exe` |
| Linux or macOS archive | `./quesadilla --check` | `./quesadilla` |
| Source | `cargo run --locked -- --check` | `cargo run --locked` |

Wait for `gateway is ready`, then send `/ping` in Matador. Expect `Pong.` Stop with Ctrl+C. On Unix, SIGTERM also starts a graceful shutdown.

`--check` validates local settings, not credentials or installation. `--commands` prints the registration JSON without publisher IDs. `--version` and `--help` work without configuration. These four flags stay offline.

`--probe` contacts only `https://matador.chat`. It reads the bot identity, connects until `READY` and disconnects. The bot may appear online briefly. It does not register commands or send messages. See [what the probe verifies](docs/verification.md).

### Try the commands

| Command | What happens |
| --- | --- |
| `/ping` | Sends a public `Pong.` |
| `/help` | Lists unrestricted commands privately, using the same descriptions as registration. |
| `/about` | Opens a private version card. Choose Chili, Lime or Blue corn to recolor it in place. |
| `/showcase` | Suggests topics and sends a public card. Open the form, pick a menu entry or update the card. Form and menu replies are private. The bot does not store submissions. |
| `/announce` | Opens a draft form for the configured publisher. Disabled by default. |

## Post a notice

1. Set `MATADOR_ANNOUNCERS=123:456` in `.env`, replacing `123` with your server ID and `456` with the publisher's person ID. For another server, append a comma and another pair. The bot accepts one publisher per server.
2. Run `--check`, then restart the bot. The command follows the configured registration scope. Other people may see it, but only the specified publisher can use it.
3. In the destination channel, run `/announce`. Enter a title such as `Library hours` and a message such as `The library stays open until 8 pm on Thursday.` Use up to 80 characters for the title and 1,000 for the message. Leave out `@` to avoid notifications.
4. Check the private preview. Choose **Post to this channel** or **Discard**. Each step expires after five minutes. Starting another draft in the same server replaces the previous one.

Drafts live in memory. A restart clears them. Confirmation consumes a draft before the network request, so if the answer fails, check the channel before starting again. The bot never retries publication automatically.

## Follow a ping

```mermaid
sequenceDiagram
    participant M as Matador
    participant Q as Quesadilla
    participant H as Handler
    Q->>M: Replace scoped or global commands
    M-->>Q: READY over WebSocket
    M-->>Q: INTERACTION /ping
    Q->>H: Queue and route by kind and name
    H-->>Q: Public message "Pong."
    Q->>M: POST one interaction answer
```

[Gateway decoding](src/matador/events/mod.rs) turns the event into typed Rust values. [Eight workers](src/app/interaction_workers.rs) share a queue of 64. The [router](src/app/interaction_router.rs) runs the [ping handler](src/app/commands/ping.rs) and the [client](src/matador/client.rs) sends its answer.

Matador allows five seconds. Quesadilla budgets 4.5 seconds locally, including queue time, and reserves the final second for the answer. It cancels late handlers and never retries the first answer. [The runtime test](tests/runtime.rs) exercises this route with a local gateway and HTTP server.

## Add a command

In `configured_catalog` in [the command catalog](src/app/commands/mod.rs), call `register_greeting(&mut catalog);` before `catalog.register_help();`. Add this function in the same module, reusing its imports. `cargo test` also compiles this example from the README.

```rust
use quesadilla::app::commands::CommandCatalog;
use quesadilla::matador::commands::CommandDefinition;
use quesadilla::matador::interactions::InteractionResponse;

fn register_greeting(catalog: &mut CommandCatalog) {
    let greeting = CommandDefinition::chat("hello", "Send a private greeting");
    catalog.register(greeting, |_| async {
        InteractionResponse::private_message("Hello from Quesadilla!")
    });
}

let mut catalog = CommandCatalog::default();
register_greeting(&mut catalog);
assert_eq!(catalog.definitions()[0].name(), "hello");
```

Only the function belongs in the module. The final three lines exercise it in isolation. Run `cargo run --locked -- --commands` to inspect the new definition before starting the bot.

For a command with options, start with [showcase](src/app/commands/showcase.rs) and [its routing tests](tests/interaction_router.rs). Extract values through `InteractionContext`. Component IDs match exactly first, then fall back to the prefix before `:`. That fallback is a local convention, not a Matador permission check.

## Configuration

The process environment overrides `.env`. Only the working directory's `.env` is read, as UTF-8, up to 64 KiB. Omit unused settings rather than leaving empty values.

| Variable | Meaning |
| --- | --- |
| `MATADOR_TOKEN` | Required to start or check. Use a bot token, never a user session. |
| `MATADOR_URL` | Defaults to `https://matador.chat`. Use a trusted HTTPS origin without a path, query, fragment or credentials. HTTP is for loopback tests only. |
| `MATADOR_COMMAND_SERVER_ID` | Decimal server ID for development. Omit for global registration. Replaces `MATADOR_TEST_SERVER_ID`. |
| `MATADOR_SHOWCASE_NEEDS` | Decimal Matador permission mask for `/showcase`. Zero adds no requirement. Use Matador values, not bit assignments from another platform. |
| `MATADOR_ANNOUNCERS` | Up to 128 comma-separated `server_id:person_id` pairs. No spaces or duplicate servers. Omit to disable `/announce`. |
| `MATADOR_GATEWAY_SHARD` | Zero-based `index,count`, e.g. `0,4`. Run one process per shard. Direct messages go to shard zero. |
| `MATADOR_DELETE_SERVER_SCOPED_COMMANDS` | Defaults to `false`. Setting `true` in global mode **deletes all server-scoped command rows** after registration. Turn it off after migration. |

`needs` controls command visibility. It grants no bot permissions and does not authorize actions on buttons or forms. Never use the in-memory list of visible servers for authorization.

## Verification

Install `rustfmt`, `clippy` and `cargo-audit` for development. Tests use loopback servers and synthetic inputs. They never require a real bot token.

```sh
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

Read the [architecture guide](docs/architecture/README.md) and [Matador contract notes](docs/matador.md) before extending the client. See [Contributing](CONTRIBUTING.md), [Security](SECURITY.md) and the [Changelog](CHANGELOG.md).

The [MIT license](LICENSE) covers code and documentation. The [brand notice](assets/brand/NOTICE.md) covers the name and artwork separately.
