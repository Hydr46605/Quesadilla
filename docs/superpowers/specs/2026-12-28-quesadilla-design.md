# Quesadilla design

Date: 2026-12-28
Status: historical v0.1.0 design; the native surface design is authoritative where they differ

## Goal

Create a light local Rust scaffold for Quesadilla, a general-purpose application bot for Matador (matador.chat). The first increment connects as an official bot, registers `/ping` and `/about`, listens to the gateway, routes interactions, and answers within Matador's five-second interaction window.

## Non-goals

- No automation of normal user accounts or selfbot behavior.
- No inbound HTTPS webhook endpoint in the first increment.
- No persistent database, deployment pipeline, hosted runtime, or production observability.
- No broad API client covering every Matador endpoint.
- No command behavior beyond `/ping` and `/about`.

## Research constraints

Matador's public app model uses bot tokens, JSON REST endpoints under `/api/v1`, and one WebSocket gateway at `/api/v1/gateway`. Events use `t` for type and `d` for data. Commands are replaced as a complete list when registered. During development they can be registered for one server through the `server` query parameter. Interactions must receive an answer within five seconds unless the bot sends `wait`, after which the final answer is due within fifteen minutes.

The documented rate limits are 1000 requests per 20 seconds for a bot, 10 messages per 8 seconds per channel, and 30 webhook posts per minute. Errors carry a machine-readable `code` and a human-readable `message`. The terms require bots to be created in the developer portal and identified as bots.

The Rust crate named `matador` currently available on crates.io is not the documented bot library. The unofficial Python package `matador-chat` is new, unverified, and includes selfbot functionality; it is not a dependency or implementation base for this project.

## Architecture

Quesadilla is a single Rust package with a thin binary target, a small library target, and a clear boundary between the application and Matador.

```text
src/
  main.rs                     binary entry point
  lib.rs                      library surface used by integration tests
  config.rs                   environment parsing and validated configuration
  error.rs                    typed application errors
  app/
    mod.rs                    application module boundary
    bot.rs                    lifecycle orchestration
    command_router.rs         pure interaction routing
    commands/
      mod.rs                  command registry
      about.rs                `/about` response content
      ping.rs                 `/ping` response content
  matador/
    mod.rs                    Matador module boundary
    client.rs                 narrow authenticated REST client
    commands.rs               command definition wire types
    events.rs                 gateway and interaction wire types
    gateway.rs                owned WebSocket connection and reconnect loop
    gateway_state.rs          gateway read and reconnect state machines
    ids.rs                    validated Matador id newtype
    interactions.rs           interaction token and response wire types
    response.rs               bounded HTTP response and error reading
    token.rs                  redacted bot token newtype
```

Dependency direction is one-way: `main` depends on `app` and `matador`; `app` depends on the narrow client/gateway types and wire types; `matador` does not depend on application command logic. Pure decision-making lives in `command_router.rs` so it can be tested without network, time, or a real Matador token.

## Runtime behavior

1. `main.rs` loads configuration through `config.rs`.
2. The REST client is constructed with the bot token, base URL, timeout, and retry policy.
3. The bot resolves its application id, builds command definitions, and replaces the command list. If `MATADOR_TEST_SERVER_ID` is configured, registration is scoped to that server.
4. The gateway loop connects to `/api/v1/gateway`, reads text events, and parses only the events needed by this increment.
5. `READY` resets reconnect backoff. `INTERACTION` is passed to the pure command router. The resulting response is posted to `/api/v1/interactions/{id}/{token}`.
6. Unknown commands produce a private response explaining that the command is not available.
7. If posting one interaction answer fails, the failure is logged without tearing down an otherwise healthy gateway connection; reconnecting the socket cannot repair an interaction answer that has already missed its deadline.
8. Shutdown is initiated with Ctrl+C. The listening future owns the WebSocket; cancelling that future drops the socket and closes the connection. No fire-and-forget task is created.

## Configuration

Required:

- `MATADOR_TOKEN`: bot token from the Matador developer portal.

Optional:

- `MATADOR_URL`: defaults to `https://matador.chat`.
- `MATADOR_TEST_SERVER_ID`: when present, command registration is limited to one server.

`.env.example` documents these variables without containing secrets. `dotenvy` loads a local `.env` only when present; environment variables remain the source at runtime.

## Errors and asynchrony

Errors are represented by a typed `QuesadillaError` enum. Configuration errors name the missing or invalid variable. HTTP errors keep status, Matador error code, and message. Gateway errors are distinct from command routing errors.

All outbound HTTP requests use an explicit timeout. Retries are limited and honor `Retry-After` for HTTP 429 responses up to a declared ceiling. WebSocket connects, reads, and ping writes also have explicit timeouts. Gateway messages and frames have explicit size ceilings (8 MiB per message, 2 MiB per frame), and the write buffer is capped at 256 KiB. Gateway reconnect backoff doubles from one second to a maximum of sixty seconds and stops after ten consecutive failures; reaching `READY` resets the failure count. WebSocket ownership stays inside the gateway loop.

## Dependencies

Runtime dependencies: `tokio`, `reqwest` with rustls, `tokio-tungstenite`, `futures-util`, `serde`, `serde_json`, `thiserror`, `tracing`, `tracing-subscriber`, and `dotenvy`.

Test dependencies: `wiremock` for HTTP contract tests and Tokio's `test-util` feature for paused-time WebSocket tests.

`Cargo.lock` is committed. Direct dependency versions are selected conservatively, preferring releases published at least seven days before implementation where a suitable release exists.

## Testing

Unit tests cover:

- valid and invalid configuration parsing
- interaction routing for `/ping`, `/about`, unknown commands, and malformed input at the boundary
- gateway event deserialization
- validated Matador id and token boundaries, including secret redaction

Contract-style tests use a local HTTP mock to verify:

- authorization header shape
- command replacement request shape
- interaction answer request shape, including token path encoding
- typed error mapping for Matador-style error bodies
- disabled credential-following redirects
- response body size ceilings
- rate-limit retry behavior, and its deliberate absence for interaction answers

Local WebSocket tests verify that `READY` reaches the owned event handler and that a missing `READY` times out. Gateway state tests cover the reconnect ceiling and reset behavior.

Verification commands:

```text
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo build
cargo audit
```

## Repository hygiene

The repository starts on `main` with a `.gitignore` for Rust and local environment files, plus `.gitattributes` for consistent LF line endings. `AGENTS.md` records verification commands and project conventions. `docs/research/matador-api.md` captures the research notes used by this design and identifies the authoritative public sources. Commits use Conventional Commits.
