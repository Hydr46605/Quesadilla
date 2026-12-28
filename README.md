# Quesadilla

Quesadilla is a Rust bot application for [Matador.chat](https://matador.chat). It is a small but production-oriented foundation for a multi-guild Matador application: typed wire boundaries, global command registration, native interaction components, bounded interaction workers, gateway recovery, rate-limit awareness, and explicit security constraints.

The current application is still a scaffold rather than a finished product. It ships three working commands that exercise the runtime and Matador's native interaction surface.

## Features

- Multi-guild command registration through Matador's global application command list.
- Optional single-server command registration for development.
- Typed server ids, interaction context ids, and zero-based gateway shard configuration.
- `READY`-authoritative tracking of visible server installations, with opportunistic server lifecycle updates.
- Native Matador cards, buttons, menus, forms, suggestions, private responses, and in-place updates.
- Interaction responses inside Matador's deadline, with bounded workers, cancellation, panic isolation, backpressure, and owned shutdown.
- Hardened HTTP and WebSocket boundaries: no credential-following redirects, explicit timeouts, bounded response bodies and frames, sanitized diagnostics, and typed tokens.
- Opt-in cleanup of obsolete server-scoped command rows during migration to global commands.
- GitHub Actions validation and tag-driven cross-platform releases.

## Requirements

- A recent stable Rust toolchain with `rustfmt` and `clippy`.
- A Matador application and bot token from the Matador developer portal.
- The bot application installed in at least one Matador server for server-visible behavior.

## Quick start

Clone the repository, then create a local environment file:

```sh
cp .env.example .env
```

On Windows PowerShell, use:

```powershell
Copy-Item .env.example .env
```

Edit `.env` and set `MATADOR_TOKEN` to the bot token. Never commit this file.

Run the bot:

```sh
cargo run
```

At startup Quesadilla replaces the application's command list, connects to the gateway, waits for `READY`, and then answers interactions. By default commands are registered globally for every server where the application is installed.

## Configuration

| Variable | Required | Meaning |
| --- | --- | --- |
| `MATADOR_TOKEN` | Yes | Bot token from the Matador developer portal. |
| `MATADOR_URL` | No | Matador base URL. Defaults to `https://matador.chat`. Plain HTTP is accepted only for loopback contract tests. |
| `MATADOR_COMMAND_SERVER_ID` | No | Explicit single-server development scope for command registration. Omit it for normal multi-guild global registration. |
| `MATADOR_DELETE_SERVER_SCOPED_COMMANDS` | No | Exactly `true` or `false`; default `false`. When `true` in global mode, server-scoped command rows are deleted after global registration. This is a migration cleanup switch, not a routine synchronization feature. |
| `MATADOR_GATEWAY_SHARD` | No | Zero-based shard pair in exactly `index,count` form, for example `0,4`. One process owns one gateway connection and at most one shard pair. |

`MATADOR_TEST_SERVER_ID` was removed. If it is still present and non-empty, startup fails explicitly; use `MATADOR_COMMAND_SERVER_ID` for development scoping.

## Available commands

- `/ping` — checks that the bot is answering.
- `/about` — describes the bot.
- `/showcase` — demonstrates native cards, action and link buttons, menus, forms, suggestions, private responses, and interaction updates.

## Development

Run the complete local verification sequence before delivering changes:

```sh
cargo fmt --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo test --locked
cargo build --locked
cargo audit --deny warnings
```

`cargo audit` requires the `cargo-audit` executable. The committed `Cargo.lock` is part of the contract; do not let Cargo update it silently during verification.

Tests are deterministic. HTTP boundary tests use local `wiremock` servers, WebSocket behavior uses loopback servers, and no test requires a real Matador token.

## Continuous validation

`.github/workflows/validate.yml` runs on pushes to `main`, pull requests, manual dispatch, and a weekly schedule. It validates:

- GitHub Actions workflow syntax with a pinned, checksum-verified `actionlint` binary;
- GitHub Actions security audits with a pinned, checksum-verified `zizmor` binary;
- formatting;
- Clippy with warnings denied;
- tests;
- build;
- RustSec advisories with `cargo audit --deny warnings`.

GitHub Actions dependencies are pinned to commit SHAs, checkouts do not persist credentials, and workflow permissions are least-privilege.

## Releases

Release tags use exactly `vMAJOR.MINOR.PATCH`. A valid release tag must satisfy three conditions:

1. the tag version matches `version` in `Cargo.toml`;
2. `CHANGELOG.md` has a matching entry;
3. the tagged source passes the complete validation sequence.

Pushing a tag such as `v0.5.0` starts `.github/workflows/release.yml`. The workflow builds release binaries for:

- Linux `x86_64-unknown-linux-gnu` as `.tar.gz`;
- Windows `x86_64-pc-windows-msvc` as `.zip`;
- macOS `aarch64-apple-darwin` as `.tar.gz`.

Every archive contains the binary and `.env.example`. Each archive has a `.sha256` file, and the release job verifies those checksums before publishing. To verify a downloaded archive locally, run `sha256sum -c <archive>.sha256` on Linux or macOS with GNU coreutils, or compare the hash with `Get-FileHash -Algorithm SHA256` on Windows.

For a maintainer, the release sequence is:

```sh
git tag -a vX.Y.Z -m "Quesadilla vX.Y.Z"
git push origin vX.Y.Z
```

Push release tags individually. GitHub does not create tag push events when more than three tags are pushed in one push operation.

## Project layout

```text
src/
  main.rs                  composition root
  config.rs                validated environment configuration
  app/                     application behavior and interaction routing
  matador/                 typed Matador wire, HTTP, WebSocket, and rate-limit boundary
tests/                     deterministic unit and contract tests
docs/research/             verified Matador platform observations
docs/superpowers/specs/    approved design documents
.github/workflows/         validation and release automation
```

## Security notes

- Keep bot tokens and interaction tokens out of source, tests, documentation, logs, and diagnostics.
- Do not use Quesadilla as a selfbot or automate normal user accounts; Matador bots must come from the developer portal.
- Treat `MATADOR_DELETE_SERVER_SCOPED_COMMANDS=true` as destructive migration cleanup. It deletes server-scoped command rows for the application.
- The in-memory installation set is observational only. Do not use it as an authorization oracle; Matador remains authoritative for interaction delivery.
- HTTP responses, WebSocket messages, retries, redirects, and interaction deadlines are deliberately bounded at the transport boundary.

## Further documentation

- [Matador API research](docs/research/matador-api.md)
- [Initial design](docs/superpowers/specs/2026-12-28-quesadilla-design.md)
- [Native interaction surface design](docs/superpowers/specs/2026-12-28-quesadilla-native-surface-design.md)
- [Multi-guild installation design](docs/superpowers/specs/2026-12-28-quesadilla-multi-guild-design.md)
- [Changelog](CHANGELOG.md)
