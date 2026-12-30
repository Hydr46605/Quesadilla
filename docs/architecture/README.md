# Architecture

The [binary](../../src/main.rs) chooses a mode before constructing the bot. Offline inspection never creates a client. The online `--probe` path checks identity and waits for one `READY`, without creating a router or a worker pool.

## Torero integration

Quesadilla is a standalone application. Cargo resolves [Torero](https://crates.io/crates/torero/1.10.0) with `interaction-permissions`. Torero owns Matador HTTP, gateway decoding and scheduling. Quesadilla owns server policy, user-visible behavior and separate clients for public Discord templates and Last.fm lookups. Those clients never receive the Matador token. See [fork setup](../../CONTRIBUTING.md#start-a-fork).

1. The [router](../../src/app/commands/mod.rs) binds the base commands. Both `--commands` and registration use [the catalog](../../src/app/greetings/mod.rs), which adds utilities and, when administrators are configured, server commands without opening storage. Only a configured listener installs the server handlers and runs migrations. [Help](../../src/app/commands/help.rs) checks the current audience. A shortcut is not a grant.
2. `--register` runs [registration](../../src/app/command_registration.rs) and exits. Only explicit global cleanup can remove server-scoped rows. Both listener entry points (no arguments and `--listen`) skip this entire step, including the identity request.
3. The [application](../../src/app/bot.rs) passes the client and router to `torero::Bot`. Torero waits for `READY`, reconnects without registering, and drains workers on shutdown. Eight workers share 64 queue slots by default. The 4.5-second budget includes queue time and reserves a second for the initial answer.
4. Torero routes by kind and name. Buttons, menus and forms try an exact match before the prefix preceding `:`. Unmatched interactions get no answer. The SDK validates each `Reply` and attempts the initial HTTP answer once.
5. The [observer](../../src/app/diagnostics.rs) normally receives only `READY`, with room for one pending observation. With server settings enabled it also receives `MEMBER_JOIN` and `MEMBER_LEAVE`, with 128 slots. Role assignments on join do not depend on greetings being enabled. There is no second directory reconstructed from a lossy queue.

## Server greetings

The [private panel](../../src/app/greetings/panel.rs) binds one active draft per configured server/person pair to its source channel. Component IDs identify steps, not privileges. The native form can close without a callback, so the form and underlying preview compete for a single draft. Successful saves use a conditional SQL insert or revision-checked update. A delayed second administrator cannot overwrite a newer revision. Settings are scoped by `(server_id, kind)` in a database dedicated to this bot.

[Delivery](../../src/app/greetings/delivery.rs) hashes each server onto one of four ordered lanes with 64 slots each. Each lane checks current settings before sending. A 30-second window suppresses repeated events of the same kind for the same server and person. An opposite event resets that decision immediately. The window holds at most 4,096 entries per lane and is swept every 30 seconds. It survives reconnects but not process restarts. READY never triggers a greeting.

This is best-effort delivery. A saturated observer, full lane or duplicate window, expired job, missing gateway event or failed send can lose a greeting. A send in flight may finish after settings change. Torero owns rate limits and transport. Quesadilla does not retry ambiguous writes. On shutdown the observer allows five seconds for the lanes to drain.

## Runtime diagnostics

Torero updates the server cache before filtering activity. With `/config`, the panel and observer share a single cache. It counts servers, channels, members, roles, assignments and channel exceptions. It holds identifiers, text channel names and permission metadata, not message bodies. On disconnect the cache clears. Invalid data or an exceeded budget makes the cache unavailable until a valid `READY`. Commands continue running. Neither the cache nor a role position proves permission.

The channel picker retains only the offered page's IDs in the session. It checks the selection against that page and checks membership in the server again before persisting the destination. Explicit administrators retain current-channel access when metadata is missing. The optional owner policy also requires a fresh administrator bit on each interaction; its wire contract remains experimental.

Every minute and after workers stop, the process reports cumulative interaction counters for that shard. `rejected` counts failed queue admissions; `expired` counts admitted jobs that ran out of time. `unmatched` indicates a missing local route. `answered` includes successful private fallbacks, so it can overlap `handler_errors` or `panics`. Check `answer_errors` separately. `observer_full` and `observer_closed` concern diagnostics and membership events, not command delivery. Counters reset on process restart, not reconnect.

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
