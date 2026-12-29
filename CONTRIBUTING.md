# Contributing to Quesadilla

## Start a fork

This branch pins Torero 1.10.0 by **path**. A checkout of Quesadilla alone
will not build. Put the matching private SDK source (code revision
`eb3c5e5`) alongside it, with this exact capitalization:

```text
workspace/
  Torero/Cargo.toml
  Quesadilla/Cargo.toml
```

Use stable Rust with edition 2024 support. From `Quesadilla/`, without a
token or `.env`, run:

```sh
cargo run --locked -- --commands
cargo test --locked --test interaction_router
cargo test --locked instant_utilities
cargo doc --locked -p torero --no-deps
```

The first command prints the catalog, not a live registration. The last
builds the API reference for this exact SDK under `target/doc/torero/`.
If Cargo cannot read `../Torero/Cargo.toml`, check the sibling directory
before changing versions. Hosted CI needs the same checkout arrangement
until this dependency is available in the registry.

Use a new Matador application and working directory for live development.
Do not copy `.env`, `.quesadilla-art`, database files or private backups.
Use your own name and artwork under the [brand terms](assets/brand/NOTICE.md).
For a text-only first run, leave picture variables unset and skip uploads.

## Choose a command path

| What you need | Where to start | How to check it |
| --- | --- | --- |
| A standalone reply | Add a module next to [About](src/app/commands/about.rs) and call its `register` from `commands::build`. | Check `--commands` and route a synthetic chat event. |
| A utility using an option or a button | Follow `/teams` or `/rps` in [utility](src/app/utility.rs). Keep its definition, destructuring, handler and route list in sync. | Exercise the command with `settings: None` and click its actual returned button. |
| Server-owned data | Follow `/faq` in [greetings](src/app/greetings/mod.rs). Add the same definition to `catalog` for offline inspection and the handler to `install` for listeners. | Test both configured and unconfigured catalogs, a second server, restart and a stale confirmation. |

`router.button("play-rps", ...)` matches `play-rps:rock` when there is no
exact registration. `ctx.name()` is still `play-rps:rock`; use
`ctx.component_argument()` to read `rock`. Match only the intended actions.
Authorize the caller again on each click. For stateful writes, bind the
review to the server, person and channel, then check the revision and
consume the confirmation before sending a request.

Add a discoverable entry to [Help](src/app/commands/help.rs). Keep the
description global, short and specific about who can use it. A command
listed by `--commands` but unanswered in a fixture usually means that
the listener registration, interaction kind or component prefix is missing.

## Change the language or copy

Wrap the handler with `languages.wrap` so the request runs in its server's
language. Call `tr("English label", "Testo italiano")` inside the handler,
not during registration. The first argument is the exact key for the six
[UTF-8 JSON catalogs](locales/). If you change the English text, rename
the key in all six. Use distinct keys when the same English word needs
different translations. Never translate a user message, command name,
component ID or persisted value.

Run `python locales/check.py` (Python 3, standard library) and
`cargo test --locked language`. The script checks literal keys, duplicate
entries, numbers, command paths and placeholders. It does not judge
grammar. Rebuild after any catalog edit: the files are embedded, not
loaded from the working directory.

For a new language, add the catalog and update `Language` in
[language.rs](src/app/language.rs), including `ALL`, its native name,
code and catalog mapping. Add a **new** migration widening the language
constraint, never edit an applied migration. Verify the label fits on a
phone and switching back leaves saved text unchanged.

## Where a change belongs

- Put behavior and authorization in `src/app/`. Register the command and its handler together. Do not trust the button ID, the command picker or the server installation list as proof of permission.
- Use [Torero](https://github.com/Hydr46605/Torero) for transports, rate limits and wire types. Propose protocol changes there, then update the pinned dependency and lockfile here. Keep [the contract notes](docs/matador.md) clear about which behavior comes from documentation or observation.
- Keep startup in `src/main.rs`. Update `.env.example`, CLI output and the setup guide when a configuration option changes.

Test both the intended result and a failure. Use synthetic payloads, `wiremock` and loopback WebSockets. Control time in tests that depend on expiration. Never include an interaction URL, real ID, credential, `.env` file or raw gateway capture in a fixture.

### Persist a server setting

1. Add the next numbered SQL file under `migrations/`. Use an explicit
   `server_id` in the primary key, foreign keys and every query. A setting
   keyed by channel needs `(server_id, channel_id)`, not a process default.
2. Pass `store.pool()` from `greetings::install` to a feature module.
   Keep SQL with that feature. Bind values using `$1`, `$2` as in
   [the ticket store](src/app/tickets/store.rs). Do not open another
   connection pool or run migrations from `--commands`.
3. For an editable setting, include a revision in the write condition.
   If another admin saves first, show the new state instead of silently
   overwriting it. See `set_language` in [store.rs](src/app/greetings/store.rs)
   for a compare-and-set using the previous value instead of a counter.
4. Exercise a fresh database and an upgrade from the previous schema.
   With `QUESADILLA_TEST_POSTGRES` set to a **disposable** database, run
   `cargo test --locked --lib postgres_migrates -- --ignored`. This test
   writes fixture data. Never point it at the listener's database.

For private release checks, use `cargo build --release --locked` and
inspect the local binary with `--version` and `--commands`. Neither step
publishes the build. Keep the archive, checksum and test captures out of
source control. Pushing a release tag triggers the public release workflow.

## Before opening a pull request

Run [the verification commands](README.md#verification) with stable Rust, `rustfmt`, `clippy` and `cargo-audit`. Include any intentional lockfile changes. Do not run a normal startup against a shared application just to test a change.

Use Conventional Commits, for example `fix(announce): reject stale confirmations`. Describe the behavior change, how you tested it and any migration steps. Record user-visible changes in [the changelog](CHANGELOG.md). Report sensitive problems through [the security process](SECURITY.md).

## AI-assisted development

AI tools helped develop Quesadilla's Rust code, tests and documentation. The badge describes how the project was built. The bot does not call an AI service or send messages to a model.

Contributors are responsible for reviewing and testing the changes they submit. Keep credentials, user messages and private gateway payloads out of prompts. Disclose material AI assistance in the pull request along with the checks you performed.

The [MIT license](LICENSE) applies to code and documentation. See the [separate terms for brand assets](assets/brand/NOTICE.md).
