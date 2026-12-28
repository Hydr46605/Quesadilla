# Quesadilla agent notes

## Verification

Run these commands before delivering changes:

```text
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo build
cargo audit
```

The project-local `.cargo/config.toml` keeps build artifacts in `target/` because the machine-level Cargo configuration points to a drive that is not always available.

## Secrets

`MATADOR_TOKEN` and other credentials live only in `.env` or the process environment. `.env` is ignored by git. Never print, commit, or copy token values into source, tests, documentation, logs, or error messages.

## Project conventions

- Rust 2024, strict type boundaries, no `unsafe` code.
- Keep `src/main.rs` thin; composition happens there, behavior in small modules.
- `src/matador/` owns external wire formats, HTTP, WebSocket, timeouts, and retries.
- Do not follow HTTP redirects with bot credentials, include URLs containing interaction tokens in errors, or read unbounded HTTP response bodies or WebSocket messages.
- Interaction answers are deadline-sensitive; do not add retry behavior that can push them outside Matador's five-second window.
- `src/app/` owns application behavior and pure command routing.
- New behavior needs deterministic tests; HTTP boundary behavior uses `wiremock`, and WebSocket behavior uses a local loopback server.
- Commit messages use Conventional Commits.
