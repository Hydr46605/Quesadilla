# Architecture

The [binary](../../src/main.rs) chooses a mode before constructing the bot. Offline inspection never creates a client. The online `--probe` path checks identity and waits for one `READY`, without creating a router or a worker pool.

## Serving interactions

1. The [catalog](../../src/app/commands/mod.rs) pairs command definitions with handlers. The CLI prints the same definitions that startup sends to Matador. Register a command before building `/help` so the list uses the final descriptions.
2. [Registration](../../src/app/command_registration.rs) replaces the selected command list. Global and server-scoped lists coexist. Migration cleanup is separate and opt-in.
3. The [gateway](../../src/matador/gateway.rs) waits for `READY`. It replaces the installation snapshot on reconnect. That snapshot describes visibility, never authority.
4. The [worker pool](../../src/app/interaction_workers.rs) budgets 4.5 seconds from submission, including queue time. Eight workers share 64 queued jobs. A blocked handler cannot consume the last second reserved for the HTTP answer.
5. The [router](../../src/app/interaction_router.rs) selects a handler by kind and name. Exact component IDs win over the prefix before `:`. Handlers return typed responses; the [client](../../src/matador/client.rs) sends the initial answer once.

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
