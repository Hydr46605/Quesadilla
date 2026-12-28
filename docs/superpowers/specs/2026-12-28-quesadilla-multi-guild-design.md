# Quesadilla multi-guild installation design

Date: 2026-12-28
Status: approved for implementation

## Goal

Make Quesadilla's runtime and command registration model suitable for one application installed in many Matador servers. The system must not assume one test server, must keep server identity typed at interaction boundaries, must understand the server list exposed by the gateway, and must offer a documented horizontal scaling path through Matador gateway shards.

## Evidence and constraints

Matador's embedded developer documentation states these relevant facts:

- applications are added to servers through the application invite link; Quesadilla does not install itself into a server;
- replacing commands without `?server=` writes the application's global command list;
- adding `?server=` scopes command registration to one server and is intended for testing;
- `READY` is the first gateway event and carries everything the bot can see;
- large bots can split servers across gateway connections with `?shard=index,count`, and direct messages always go to shard zero.

Live observations on 2026-12-28 add these facts:

- the test application's `READY` payload contains a top-level `servers` array whose entries include an `id`;
- `/api/v1/bot` exposes the application id and a numeric `servers` count, not the server id list;
- global command rows and server-scoped command rows coexist after writing both scopes;
- `GET /api/v1/apps/{app}/commands` returns rows with `id`, `name`, `app_id`, and nullable `server_id`;
- `DELETE /api/v1/apps/{app}/commands/{command}` was previously observed to remove a command row with HTTP 204;
- the gateway event vocabulary includes `SERVER_CREATE`, `SERVER_UPDATE`, and `SERVER_DELETE`, but their exact payload shapes are not officially documented.

The last two command operations and the server lifecycle payload shapes are therefore treated as live-observed or inferred contract, not as authoritative documented contract. Global `PUT` registration and the `READY` server list remain the authoritative paths.

## Approved scope decision

The owner approved cleanup opt-in. Quesadilla must never delete server-scoped command rows by default. An explicit configuration variable may enable that cleanup in global registration mode. Without that variable, server-scoped rows are left untouched.

## Non-goals

- No OAuth or invite-link server installation flow is implemented. Installation remains an external Matador portal/invite action.
- No multi-process shard orchestrator is implemented. One Quesadilla process owns at most one configured gateway shard.
- No persistent storage is implemented. The storage guidance is updated so the first real feature is tenant-aware.
- No per-server custom command definitions are implemented. The application has one static command catalog plus an explicit single-server development scope.
- No per-server worker fairness scheduler is implemented. Existing bounded workers remain the local concurrency ceiling; sharding is the documented horizontal isolation mechanism.
- No server administration, member, role, channel, or broad REST surface is added.

## Configuration

`AppConfig` becomes multi-guild-aware:

- `MATADOR_TOKEN` remains required;
- `MATADOR_URL` remains optional and unchanged;
- `MATADOR_COMMAND_SERVER_ID` is optional. When set to a valid server id, command registration is scoped to that server for development. When absent, registration is global;
- `MATADOR_DELETE_SERVER_SCOPED_COMMANDS` is optional and accepts only `true` or `false`. The default is `false`. `true` is valid only with global command registration;
- `MATADOR_GATEWAY_SHARD` is optional and uses exactly `index,count`, with decimal unsigned integers, `count > 0`, and `index < count`.

`MATADOR_TEST_SERVER_ID` is removed. If it is still present and non-empty, configuration fails explicitly instead of silently changing the registration scope. This is a migration guard, not support for a second configuration path.

Environment parsing moves behind a typed input struct so adding configuration does not create long positional parameter lists.

## Typed server identity

A `ServerId` newtype is added beside `MatadorId`. It validates the same wire format but prevents accidental substitution of an arbitrary id where a server id is required.

The following boundaries use `ServerId`:

- `MATADOR_COMMAND_SERVER_ID` and command registration scope;
- interaction context `server_id`;
- `READY` server ids;
- server lifecycle events;
- registered command rows returned by the command-list endpoint.

Other ids remain `MatadorId` in this increment. Widening every id type is not needed to prove the multi-guild boundary and would expand the patch without changing behavior.

## Command registration and drift cleanup

The command registration model is represented as one enum whose invalid states are unrepresentable:

- `Global { prune_server_scoped_commands }`
- `Server(ServerId)`

Startup registration performs these steps:

1. fetch the bot application;
2. replace the command list in the selected scope;
3. if and only if the scope is global and pruning is enabled, list registered commands and delete rows whose `server_id` is present.

Deletion uses the live-observed command row endpoints and bounded concurrency of four. `DELETE` is idempotent, so the existing bounded retry policy may apply. Any deletion failure fails startup visibly; silently leaving a partially reconciled command catalog would hide deployment drift.

When pruning is disabled, Quesadilla does not call the list or delete endpoints. This keeps the default path on documented registration behavior and avoids destructive or non-authoritative operations unless the operator opts in.

## READY and server lifecycle awareness

`GatewayEvent::Ready` carries a `ReadyEvent` containing the set of visible server ids. Parsing keeps only ids and discards server names, member data, channel data, and other state. This is intentional privacy and memory minimization for the scaffold.

`SERVER_CREATE` and `SERVER_DELETE` are parsed opportunistically into server id lifecycle events. The boundary accepts the observed/probable shapes without making them authoritative:

- a direct id string;
- an object with `id`;
- an object with `server_id`;
- an object with a nested `server` in one of those shapes.

Unsupported lifecycle payload shapes are ignored for forward compatibility. They do not poison the gateway connection. The next `READY` remains the authoritative repair mechanism. `SERVER_UPDATE` remains ignored because a server id is immutable and Quesadilla stores no mutable server profile data.

An owned in-memory `ServerInstallations` value lives in `app/`. It contains only a set of `ServerId` values. The gateway event handler replaces the set on `READY`, inserts on create, and removes on delete. Read/write access is serialized inside the value; there is no global mutable state. The directory is observational runtime state, not an authorization oracle: Matador remains authoritative for whether an interaction may arrive.

## Gateway sharding

`GatewayShard` is a typed value with `index` and `count`. Construction rejects zero count and `index >= count`.

When configured, the gateway connects to `/api/v1/gateway?shard=index,count`. When absent, the URL remains unchanged. One process still owns one connection. Running multiple shards means running multiple configured processes; coordinating those processes is deliberately outside this increment.

## Runtime behavior

Interaction routing remains stateless across servers. Interactions already carry optional contextual server ids; after this change those ids are typed as `ServerId`. Direct messages and personal contexts remain valid with no server id.

The existing bounded interaction worker pool is unchanged. It provides one global memory and outbound-concurrency ceiling. This is sufficient for the current low-traffic scaffold. Per-server fair queuing is deferred until real traffic evidence exists because correct reordering is substantially more complex than a semaphore.


## Security and privacy

- Server names, member lists, channel data, and server metadata are not retained by the scaffold.
- `ServerId` values are operational identifiers, not secrets, but they are not written to documentation fixtures as real live ids.
- The command cleanup flag is explicit, defaults off, and is invalid in server-scoped development mode.
- Interaction token handling, redirect policy, bounded payloads, and rate-limit behavior remain unchanged.
- Sharding configuration does not weaken the existing base-url validation.

## Performance

- `READY` parsing keeps only a bounded-by-platform set of server ids instead of cloning full server objects.
- Server lifecycle updates are O(log n) set operations.
- Command pruning is opt-in and bounded to four concurrent deletes.
- The interaction fast path remains unchanged.
- Sharding adds at most one query pair to connection setup.

## Error handling

- Malformed `READY` server lists fail event parsing because `READY` is authoritative contract.
- Unsupported server lifecycle payload shapes are ignored because they are inferred contract.
- Invalid shard or cleanup configuration fails before network access.
- Command prune failures fail startup visibly after the replacement write.
- Existing interaction deadline, gateway reconnect, and HTTP error behavior remains unchanged.

## Testing strategy

Unit tests cover:

- `ServerId` validation and serialization;
- typed environment parsing, shard validation, cleanup flag validation, and removed-variable rejection;
- `READY` server id extraction, lifecycle shape normalization, malformed lifecycle forward compatibility, and interaction server id typing;
- server installation set replacement, insertion, and removal.

Contract tests cover:

- global command registration without a `server` query;
- server-scoped registration with `MATADOR_COMMAND_SERVER_ID` semantics;
- command-list parsing with global and server-scoped rows;
- command deletion paths;
- pruning enabled versus disabled;
- no list/delete calls in the default path;
- gateway shard query construction.

A live smoke test uses the disposable test application only after static verification. It verifies global registration, opt-in cleanup of the currently duplicated server-scoped rows, gateway `READY`, and absence of secrets in logs. The server id values themselves may be logged as operational ids, but tokens must not appear.

## Documentation updates

- `docs/research/matador-api.md` records the newly verified `READY` shape, command-scope coexistence, command row list shape, `/bot` server count, sharding, and the non-authoritative lifecycle evidence.
- `AGENTS.md` gains the multi-guild tenancy rule for future storage.
- `.env.example` documents the new variables and removes `MATADOR_TEST_SERVER_ID`.
- `CHANGELOG.md` and `Cargo.toml` move to `0.5.0` because this is a new feature with a declared configuration break in 0.x.

## Completion criteria

1. Global registration is the default and server-scoped registration requires explicit configuration.
2. The removed test variable cannot silently change behavior.
3. Interactions and registration use typed `ServerId` where a server identity is required.
4. `READY` updates an owned in-memory server installation set without retaining server metadata.
5. Server create/delete events update that set when their payload shape exposes an id.
6. Optional shard configuration produces the documented gateway query.
7. Server-scoped command rows are never deleted unless the explicit opt-in flag is true in global mode.
8. Full verification passes: `cargo fmt --check`, Clippy with warnings denied, tests, build, and audit.
9. The implementation is committed with Conventional Commits and a `0.5.0` changelog entry.
