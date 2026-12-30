# Matador contracts and evidence

Last reviewed: 2026-12-30. Matador may change behavior independently of this repository.

| Evidence | What we rely on | What it does not establish |
| --- | --- | --- |
| Published bot documentation | Bot authentication, gateway, command replacement, native responses and time limits | Every shape of an incoming interaction |
| Observations from a test application | `READY.servers`, command rows and component validation on the dates below | A stable guarantee across platform versions |
| Torero and Quesadilla conventions | Component routing, announcement authorization, local timeouts and retry rules | A platform permission or a promise about delivery |

The [verification guide](verification.md) separates the read-only probe from tests that write to a server.

For 2.3.0, the [community media client](https://github.com/Bjarnos/matador-chat/blob/97f286d1fb3a296d4dce6e04ad9c77fd6df53063/matador/api.py#L338-L347) describes `POST /api/v1/media` and a download path without the `u-` prefix. Torero calls the upload method `upload_avatar`; it does not edit the profile. Quesadilla sends the returned name as `picture`, not as a channel attachment. Acceptance of these names on interaction cards still needs a live test. The experimental owner policy assumes a top-level per-interaction `permissions` mask for the actor. The published bot guide does not guarantee that field. Do not enable this policy on a production server without confirming its semantics.

## Invitation evidence

The web portal's OAuth2 generator includes `client_id`, `scope` and
`permissions` in `/authorize`. Its bot permission choices include message,
file, role, kick and ban permissions. The guide lists `bot` and `commands`
as installation scopes. This is evidence for a request, not for what a
server grants. No separate permission for creating emoji was established.
The `public` onboarding policy has the same interaction-mask prerequisite
as experimental `owner`. Never infer that mask from `READY` or `needs`.

## Sources

- Public Matador site and [developer documentation](https://matador.chat/developers/docs), including the embedded *Building on Matador* text in web build `e3066297e521`
- OpenID Connect discovery document: <https://matador.chat/.well-known/openid-configuration>
- Public crates.io metadata for the `matador` crate name
- Public PyPI and repository metadata for the unofficial `matador-chat` Python package

## Platform model

Matador is a chat platform by Relic Inc. Applications are created in the developer portal. A bot receives a token there and uses it as its password. Bot accounts must be created through the developer portal and represented as bots; automating a normal user account is outside the supported model.

The HTTP API is rooted at `/api/v1`. Bodies are JSON. IDs are 64-bit numbers serialized as strings. Errors contain a machine-readable `code` and a human-readable `message`.

Bot authentication uses this header shape:

```text
Authorization: Bot <token>
```

## Gateway

Bots hear events through one WebSocket at:

```text
/api/v1/gateway
```

The same bot authorization header is used. Every event has a type in `t` and data in `d`. `READY` arrives first and carries the state the bot can see. Live observation confirms that the test application's `READY` payload contains a top-level `servers` array whose entries include an `id` alongside server metadata, channels, members, and roles. By default Quesadilla logs the visible server count and drops the snapshot. Operators may opt into [Torero's bounded cache](architecture/README.md#runtime-diagnostics). If the connection drops, clients reconnect with increasing delay; the next `READY` brings the bot up to date. Large bots can shard with `?shard=index,count`; the index is zero-based, so shard zero of four uses `?shard=0,4`. Direct messages go to shard zero.

The gateway event vocabulary includes `SERVER_CREATE`, `SERVER_UPDATE`, and `SERVER_DELETE`. Their exact payload shapes are not part of the authoritative embedded documentation. Quesadilla treats create/delete id extraction as opportunistic, ignores unsupported shapes, and relies on the next authoritative `READY` for repair.

Developer-portal switches control how much data a bot receives:

- server members
- presence
- message content

## Commands and interactions

Command registration replaces the application's whole command list with one request:

```text
PUT /api/v1/apps/{app}/commands
```

Without a query parameter this writes the global multi-server command list. For development, the `server` query parameter scopes registration to one server.

An incoming command produces an `INTERACTION` event. On 2026-12-29 the live gateway delivered `/help` and `/config` with `kind: "command"`, not the registration kind `"chat"`. Torero 1.9.2 accepts both spellings for chat handlers. The response endpoint is:

```text
POST /api/v1/interactions/{id}/{token}
```

The interaction token is part of the path and must be treated as secret-like operational data. Commands must be answered within five seconds. A response can instead set `wait`, after which the real answer is due within fifteen minutes. `PATCH` edits the answer and `DELETE` withdraws it.

The embedded route inventory also lists channel-message routes:

```text
GET,POST     /channels/{channel}/messages
PATCH,DELETE /channels/{channel}/messages/{message}
```

Torero provides the channel operations. Quesadilla uses interaction replies for built-in commands, including the public announcement. It does not issue a separate channel message after the publisher confirms. Configured greetings use `Client::send_message` on `MEMBER_JOIN` and `MEMBER_LEAVE`, not interaction replies. The destination comes from the administrator's confirmed server-channel interaction.

Message responses can include `content`, `cards`, `buttons`, and `menus`. `private` restricts visibility to the invoker. `update` changes the message that a component is attached to instead of creating a new message. `form` opens a form, and `choices` supplies suggestions for a `suggest` interaction. Matador documents `previews: false` for both channel messages and answers. This input is distinct from the `preview` marker on an automatically generated card.

An interaction PATCH replaces the entire answer. Repeat `update` on an edit of an in-place update. A channel message PATCH instead keeps omitted fields and removes a component list when explicitly sent as `[]`. The current channel builder omits empty lists and does not express explicit list removal.

The documented action button styles are plain, `main: true`, or a named `color` (`red`, `green`, `blue`). Quesadilla uses plain and main actions only and omits card `color`. The platform can turn explicit person or role mentions inside a card into notifications. The showcase therefore uses a fixed topic list rather than copying arbitrary text into a public card.

Commands have kind `chat` for slash commands, or `message`/`person` for context-menu commands. Command option kinds are `text`, `number`, `flag`, `person`, `channel`, and `role`. Options can be required, can carry static `choices`, and can set `suggest` so the application is asked for choices while a person types. In live registration observations, Matador normalizes permission requirements as `needs`, a stringified integer bit mask such as `"0"`; numeric JSON values are rejected for that field. The portal describes this as hiding commands, not granting the bot rights or authorizing a later interaction. Quesadilla accepts the operator's decimal Matador mask without assigning bit names from another service.

### Card appearance and application identity

On 2026-12-30 the bot account accepted individual `PATCH /me` edits for
`avatar`, `banner` and `status`. `GET /me` and `GET /bot` both returned the
updated fields. Both media downloads matched the original looping GIFs.
This verifies the stored media, not playback in every Matador client.
These are account fields, not card pictures, server banners or developer
application settings. No personal session or private portal API is involved.

Cards use `title`, `text`, `url`, `color`, `fields`, `footer`, and `picture` inputs. Card fields use `name` and `value`. Buttons are either action buttons (`id`, `label`, optional `main`) or link buttons (`label`, `url`). Menus use `id`, `hint`, and `choices` whose entries use `value` and `label`. Forms use `id`, `title`, and `fields` whose entries use `id`, `label`, and optional `long`.

## Observed component behavior

Tests on a disposable application on 2026-12-28 produced the following results:

- card colors must look like `#fc2673`; named colors and three-digit hex colors are rejected with HTTP 422
- cards need a title, text, picture, or fields
- buttons need a label and either an id or a link
- menus need an id and 1 to 25 choices
- card `url` and `footer` inputs are accepted and returned normalized in message payloads
- card `picture` is a string input, but arbitrary URLs are rejected; valid values appear to be Matador-hosted or platform-known picture identifiers
- `preview` in returned cards is output state rather than a proven input field
- Discord-style `components` and CV2 flag fields are ignored by the message API rather than returned as message content
- no official Matador evidence currently covers Discord-like containers, separators, media galleries, or a Components V2 opt-in; those concepts remain outside Quesadilla's contract unless Matador documents or emits them

The same probes confirmed that context-menu command kinds `message` and `person` are accepted, and that command option fields `kind`, `required`, `choices`, and `suggest` round-trip in server-scoped registration. Context-menu command descriptions were returned as empty strings even when supplied, so Quesadilla does not rely on them being displayed.

## Client conventions

Interaction input payloads are less completely documented than response payloads. The unofficial Python client suggests that `options` may arrive either as an object mapping or as a list of named values, and that menu selections use a `values` array. Torero normalizes both option shapes. It rejects duplicate names and nested values. Its gateway skips interactions whose JSON `d` object exceeds 256 KiB. This is an SDK limit.

The same unofficial client treats a handler registered as `vote` as applicable to component ids such as `vote:yes`. Quesadilla adopts that as a local routing convention, not as confirmed Matador platform semantics: exact component registrations win first, then the part before the first colon may match a prefix handler, and the remainder is exposed as the component argument.

For announcements the client requires consistent server, channel and person IDs at every step. This local check deliberately rejects events with missing context. In particular, a successful `READY` does not prove that Matador will include those IDs in form submissions or clicks on private previews. Test that flow on a dedicated installation before enabling it for others.

## Registration observations

On 2026-12-28, `PUT /api/v1/apps/{app}/commands?server={server}` created distinct command rows whose `server_id` matched the test server. `GET /api/v1/apps/{app}/commands` then returned both server-scoped rows and older global rows. Passing the same `server` query parameter to `GET` did not filter those rows in this observation, so Quesadilla treats it as a write-time registration scope rather than a proven read filter. Rows expose at least `id`, `name`, `app_id`, and nullable `server_id`; Quesadilla parses only the id and server scope needed for migration cleanup.

`DELETE /api/v1/apps/{app}/commands/{command}` returned HTTP 204 when removing stale duplicated test commands. This endpoint is live-observed rather than part of the authoritative embedded documentation, so Quesadilla uses it only when an operator explicitly opts in to server-scoped row pruning in global registration mode. Repeating a scoped `PUT` left the same rows and ids in place, consistent with replacement rather than accumulation.

`/api/v1/bot` exposes the application id and a numeric `servers` count, not the visible server id list. The gateway `READY` event supplies that list at runtime.

During the version 0.5.0 smoke test, global registration succeeded without a `server` query, the explicit pruning opt-in removed three previously duplicated server-scoped rows, and an immediate second startup found zero remaining rows to prune. The same smoke reached `READY` with one visible server.

## Other platform features outside this bot

### Webhook endpoints and signatures

Applications can also receive events at an HTTPS endpoint configured in the portal. Requests carry a `matador-signature` header containing a timestamp and HMAC-SHA256 signature. The signed value is the timestamp, a full stop, and the exact request body. Receivers should compare in constant time and reject timestamps older than five minutes. Event IDs support duplicate detection. Failed endpoint deliveries are retried after 10 seconds, 1 minute, 10 minutes, 1 hour, and 6 hours.

Quesadilla has no inbound HTTP endpoint.

### OAuth and OpenID Connect

Matador supports OAuth 2 and OpenID Connect. Discovery is available at:

```text
https://matador.chat/.well-known/openid-configuration
```

Observed supported scopes:

- `identify`
- `email`
- `servers`
- `servers.join`
- `openid`
- `bot`
- `commands`

Observed token endpoint:

```text
POST https://matador.chat/api/v1/oauth/token
```

Authorization-code clients use PKCE with `S256` when they cannot hold a secret. Access tokens last one hour; refresh tokens last 30 days, rotate, and work once.

## Limits

Documented limits:

- bot: 1000 requests per 20 seconds
- bot messages: 10 messages per 8 seconds in each channel
- channel webhooks: 30 posts per minute

Exceeding a limit returns HTTP 429 with code `slow_down`. Torero retries eligible idempotent requests at most three times. A `Retry-After` interval above 60 seconds returns the error instead of retrying early. Initial interaction answers are never retried.

## Library availability

Torero 1.11.0 exposes direct channel rules through `ServerSnapshot::role_overwrite`. A missing rule list is not an empty list. Build the pinned SDK reference with `cargo doc --locked -p torero --no-deps` as described in the [fork guide](../CONTRIBUTING.md#start-a-fork).

An unofficial Python package named `matador-chat` exists, but it is new, has very little public history, is not affiliated with Matador, and includes selfbot functionality. It is useful as evidence that the HTTP API is reachable, but it is not a suitable dependency or implementation base for Quesadilla.

## Policy constraints relevant to Quesadilla

Matador's terms prohibit breaking rate limits, collecting other people's information in bulk, and automating normal user accounts as bots. Quesadilla should:

- use only the official bot token model
- keep message access limited to what the application needs
- avoid bulk collection and long-term storage of message content
- treat tokens and interaction credentials as secrets
- honor 429 responses and explicit timeouts
