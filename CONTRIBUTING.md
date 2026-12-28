# Contributing to Quesadilla

Start with the [command example](README.md#add-a-command). You can build, test and inspect registration JSON without creating a Matador application.

```sh
cargo run --locked -- --commands
cargo test --locked --test interaction_router
```

## Where a change belongs

- Put behavior and authorization in `src/app/`. Register the command and its handler together. Do not trust the button ID, the command picker or the server installation list as proof of permission.
- Use the published [Torero SDK](https://github.com/Hydr46605/Torero) for transports, rate limits and wire types. Propose protocol changes there, then update the pinned dependency and lockfile here. Keep [the contract notes](docs/matador.md) clear about which behavior comes from documentation or observation.
- Keep startup in `src/main.rs`. Update `.env.example`, CLI output and the setup guide when a configuration option changes.

Test both the intended result and a failure. Use synthetic payloads, `wiremock` and loopback WebSockets. Control time in tests that depend on expiration. Never include an interaction URL, real ID, credential, `.env` file or raw gateway capture in a fixture.

## Before opening a pull request

Run [the verification commands](README.md#verification) with stable Rust, `rustfmt`, `clippy` and `cargo-audit`. Include any intentional lockfile changes. Do not run a normal startup against a shared application just to test a change.

Use Conventional Commits, for example `fix(announce): reject stale confirmations`. Describe the behavior change, how you tested it and any migration steps. Record user-visible changes in [the changelog](CHANGELOG.md). Report sensitive problems through [the security process](SECURITY.md).

## AI-assisted development

AI tools helped develop Quesadilla's Rust code, tests and documentation. The badge describes how the project was built. The bot does not call an AI service or send messages to a model.

Contributors are responsible for reviewing and testing the changes they submit. Keep credentials, user messages and private gateway payloads out of prompts. Disclose material AI assistance in the pull request along with the checks you performed.

The [MIT license](LICENSE) applies to code and documentation. See the [separate terms for brand assets](assets/brand/NOTICE.md).
