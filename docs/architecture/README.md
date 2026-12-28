# Architecture

The [binary](../../src/main.rs) chooses a mode before constructing the bot. Offline inspection never creates a client. The online `--probe` path checks identity and waits for one `READY`, without creating a router or a worker pool.

## Torero integration

Quesadilla is a standalone application. Cargo resolves the pinned `torero` dependency from crates.io, not a sibling checkout. The executable uses the default runtime without WebRTC. Keep protocol code in [Torero](https://github.com/Hydr46605/Torero/tree/v1.1.0) and publisher policy here.

1. The [router](../../src/app/commands/mod.rs) binds Torero commands to handlers. `--commands`, `/help` and registration all read `Router::commands()`. Build `/help` last to include every unrestricted command.
2. Without arguments, [registration](../../src/app/command_registration.rs) replaces one nonempty command list. Only an explicit global cleanup can remove server-scoped rows. `--listen` skips this entire step, including the identity request.
3. The [application](../../src/app/bot.rs) passes the same client and router to `torero::Bot`. Torero waits for `READY`, reconnects without registering, and drains workers on shutdown. Eight workers share 64 queue slots. The 4.5-second budget includes queue time and reserves a second for the initial answer.
4. Torero routes by kind and name. Buttons, menus and forms try an exact match before the prefix preceding `:`. Unmatched interactions get no answer. The SDK validates each `Reply` and attempts the initial HTTP answer once.
5. A separate [observer](../../src/app/server_installations.rs) counts visible servers. Torero drops observations if its 32-slot queue fills. Each observed `READY` replaces the snapshot. No authorization check reads this count.

## Announcement lifecycle

`MATADOR_ANNOUNCERS` maps a server to one person. An empty configuration registers no command. A command visibility mask alone would not protect subsequent button clicks.

| Event | Required state | Result |
| --- | --- | --- |
| `/announce` | Authorized publisher in a server channel | Replace that server's draft with a form tied to this interaction ID. |
| Form submission | Current form ID, same server, person and channel | Validate the text and issue a private preview tied to the submission ID. |
| Post | Matching preview and publisher context | Consume the preview and return the card as a public interaction answer. |
| Discard | Matching preview and publisher context | Consume the preview and update the private message. |
| Expired, stale or mismatched event | No valid transition | Return a private error without exposing draft text. |

The [publisher](../../src/app/commands/announce.rs) holds the state lock only while checking and transitioning drafts. No network operation runs under the lock. It consumes a confirmation before the HTTP request: this prevents duplicate clicks from posting twice but cannot guarantee delivery if the request times out.

Each step has a five-minute deadline. Expired entries cannot be used and the next authorized interaction clears them from memory. The map holds at most one draft per configured server, up to 128. Reconnects preserve drafts, restarts discard them. Run one active process per shard. There is no cross-process coordination or durable queue.

## Earlier decisions

These records describe previous versions. For current wire behavior see [Matador contracts](../matador.md).

- [0.1: runtime and transport boundaries](runtime.md)
- [0.2 to 0.4: native interactions and workers](interactions.md)
- [0.5: server installations and command scope](installations.md)
