[![Quesadilla. Open the animated wordmark.](docs/art/banner.png)](docs/art/animation.gif)

**[Run the bot](#run-the-bot) · [Add a command](#add-a-command) · [Configure](#configuration) · [Verify](#verification) · [Changelog](CHANGELOG.md)**

Quesadilla is a standalone [Matador](https://matador.chat) bot written in Rust 2024. Follow `/ping` from a WebSocket event to a JSON answer, then try cards, buttons, menus and forms with `/showcase`.

The repository includes its own **unofficial, bot-only client** for the [Matador API](https://matador.chat/developers/docs). It needs no database, inbound port or user account credentials.

## Run the bot

> [!IMPORTANT]
> Starting the bot **replaces the entire command list** in the selected scope. Use a dedicated application. For a first run, set `MATADOR_COMMAND_SERVER_ID` to a development server. Without it, registration is global.

### Choose a build

**Standalone:** Download the archive for your system from [Releases](https://github.com/Hydr46605/Quesadilla/releases) when available. Verify the matching `.sha256` file, then extract the archive and open a terminal in the extracted directory. The archive includes `.env.example`. Rust is not required.

**From source:** Use a recent stable Rust toolchain, clone this repository and run these commands from its root. Neither command needs a token.

```sh
cargo build --locked
cargo run --locked -- --commands
```

### Connect to Matador

1. Create an application in the [developer portal](https://matador.chat/developers). Open **Bot** to issue a token. Use the app's invite link to add it to your test server.
2. If you have no `.env` yet, copy [`.env.example`](.env.example) to `.env` in the directory where you will run Quesadilla. Keep this file private.
3. Set `MATADOR_TOKEN` in `.env` or the process environment. Set the development server ID before starting. The built-in commands use interactions and do not require access to everyone's message content.
4. Check the plan, then run the bot using the same working directory.

| Build | Check locally | Start |
| --- | --- | --- |
| Windows archive | `.\quesadilla.exe --check` | `.\quesadilla.exe` |
| Linux or macOS archive | `./quesadilla --check` | `./quesadilla` |
| Source | `cargo run --locked -- --check` | `cargo run --locked` |

Wait for `gateway is ready`, then send `/ping` in Matador. Expect `Pong.` Stop with Ctrl+C. On Unix, SIGTERM also starts a graceful shutdown.

`--check` validates local settings, not credentials or installation. `--commands` prints the JSON registration payload, including configured permission masks. `--version` and `--help` work without configuration. None of these flags sends a request.

### Try the commands

| Command | What happens |
| --- | --- |
| `/ping` | Sends a public `Pong.` |
| `/help` | Lists unrestricted commands privately, using the same descriptions as registration. |
| `/about` | Opens a private version card. Choose Chili, Lime or Blue corn to recolor it in place. |
| `/showcase` | Suggests topics and sends a public card. Open the form, pick a menu entry or update the card. Form and menu replies are private. The bot does not store submissions. |

The `/about` buttons change only the card. To change the app icon, use **Change icon** in the portal. The repository includes a [512 px icon](docs/art/icon.png), [banner](docs/art/banner.png) and [original artwork and animation](docs/art/README.md). Matador's published bot contract does not specify a bot-token operation for editing the global avatar, banner or decorations.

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

In [the command catalog](src/app/commands/mod.rs), call `register_greeting(&mut catalog);` before `catalog.register_help();`. Add this function in the same module, reusing its imports. `cargo test` also compiles this example from the README.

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

[Validation](.github/workflows/validate.yml) also checks workflows with actionlint and zizmor. The [release workflow](.github/workflows/release.yml) builds Windows x64, Linux x64 and macOS arm64 archives when a `vMAJOR.MINOR.PATCH` tag matches both the manifest and changelog. Check downloads with `sha256sum -c <archive>.sha256` or compare `Get-FileHash -Algorithm SHA256 <archive>` with the published checksum.

See [Matador API notes](docs/research/matador-api.md) for the evidence behind the client and [design records](docs/superpowers/specs/) for earlier decisions. Never share tokens, `.env` files, raw gateway events or interaction URLs in an issue.
