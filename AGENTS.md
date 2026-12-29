# Quesadilla engineering conventions

## Verification

Run these commands before delivering changes:

```text
cargo fmt --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo test --locked
cargo build --locked
cargo audit --deny warnings
```

Tests run against local fixtures. Keep live checks separate: `--probe` reads the bot identity and waits for `READY`. No arguments and `--listen` answer interactions but skip registration and cleanup. Only `--register` replaces commands, optionally prunes server-scoped rows and exits. See [Matador verification](docs/verification.md).

## Secrets

`MATADOR_TOKEN` and other credentials live only in `.env` or the process environment. `.env` is ignored by git. Never print, commit, or copy token values into source, tests, documentation, logs, or error messages.

## Project conventions

- Rust 2024, strict type boundaries, no `unsafe` code.
- Keep `src/main.rs` thin; composition happens there, behavior in small modules.
- The published `torero` crate owns wire formats, HTTP, WebSocket, timeouts, retries and worker scheduling. Keep application policy here and avoid maintaining a second client.
- Do not follow HTTP redirects with bot credentials, include URLs containing interaction tokens in errors, or read unbounded HTTP response bodies or WebSocket messages.
- Interaction answers are deadline-sensitive; do not add retry behavior that can push them outside Matador's five-second window.
- `src/app/` owns application behavior and pure command routing.
- New behavior needs deterministic tests; HTTP boundary behavior uses `wiremock`, and WebSocket behavior uses a local loopback server.
- Commit messages use Conventional Commits.

## Platform contract decisions

- Use Matador-native names and primitives: cards, buttons, menus, forms, suggestions, and interaction updates.
- Do not model Discord Components V2 containers, separators, media galleries, or CV2 flags unless Matador documents or emits them; current evidence shows those fields are ignored by Matador's message API.
- Component colon-prefix routing is a local convention: exact registrations win first, then `name` may fall back to the part before the first colon.
- Do not implement broad REST surface area speculatively. Add endpoints in narrow vertical slices when application behavior needs them.
- Check the server, person and channel on every announcement interaction. Neither `needs` nor a component ID proves who may publish.

## GitHub automation

Validation runs in `.github/workflows/validate.yml` on pushes to `main`, pull requests, manual dispatch, and a weekly schedule. It checks workflow syntax with actionlint and workflow security with zizmor, then runs formatting, Clippy with warnings denied, tests, build, and `cargo audit --deny warnings` with the committed lockfile.

Release tags use exactly `vMAJOR.MINOR.PATCH` and must match the package version in `Cargo.toml`; every release also needs a matching `CHANGELOG.md` entry. `.github/workflows/release.yml` validates the tagged source, builds Linux, Windows, and macOS binaries with SHA-256 checksums, and creates or updates the GitHub Release from the changelog notes.

## Storage readiness

The greetings store uses SQLx with committed migrations, SQLite for local development/tests, and PostgreSQL for shared or production deployments. Name repository modules after the feature rather than creating a generic storage manager. Keep database URLs and credentials outside source control and redact diagnostics. Only listeners with configured administrators may open the database. See [the operator guide](docs/greetings.md).

Persistent features must be multi-guild tenant-aware from their first migration. Server-owned rows carry an explicit server id rather than relying on one configured server, while direct-message or global state uses an explicit nullable or separate scope. The in-memory server installation directory is observational and must not become an authorization oracle; Matador remains authoritative for interaction delivery.
