# Matador API research notes

Date: 2026-12-28

## Sources

- Public Matador site and embedded developer documentation: <https://matador.chat/> and `/developers/docs`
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

The same bot authorization header is used. Every event has a type in `t` and data in `d`. `READY` arrives first and carries the state the bot can see. If the connection drops, clients reconnect with increasing delay; the next `READY` brings the bot up to date. Large bots can shard with `?shard=0,4`; direct messages go to shard zero.

Developer-portal switches control how much data a bot receives:

- server members
- presence
- message content

## Commands and interactions

Command registration replaces the application's whole command list with one request:

```text
PUT /api/v1/apps/{app}/commands
```

For development, the `server` query parameter scopes registration to one server.

An incoming command produces an `INTERACTION` event. The response endpoint is:

```text
POST /api/v1/interactions/{id}/{token}
```

The interaction token is part of the path and must be treated as secret-like operational data. Commands must be answered within five seconds. A response can instead set `wait`, after which the real answer is due within fifteen minutes. `PATCH` edits the answer and `DELETE` withdraws it.

Message responses can include `content`, `cards`, `buttons`, and `menus`. `private` restricts visibility to the invoker. The first Quesadilla increment uses only `content` and `private`.

## Live observations from the disposable Quesadilla test application

On 2026-12-28, `PUT /api/v1/apps/{app}/commands?server={server}` created distinct command rows whose `server_id` matched the test server. `GET /api/v1/apps/{app}/commands` then returned both server-scoped rows and older global rows. Passing the same `server` query parameter to `GET` did not filter those rows in this observation, so Quesadilla treats it as a write-time registration scope rather than a proven read filter.

`DELETE /api/v1/apps/{app}/commands/{command}` returned HTTP 204 when removing the two stale global test commands. After cleanup, only the server-scoped `/ping` and `/about` rows remained. Repeating the scoped `PUT` during the final smoke test left the same two rows and ids in place, consistent with replacement rather than accumulation.

## Webhook endpoints and signatures

Applications can also receive events at an HTTPS endpoint configured in the portal. Requests carry a `matador-signature` header containing a timestamp and HMAC-SHA256 signature. The signed value is the timestamp, a full stop, and the exact request body. Receivers should compare in constant time and reject timestamps older than five minutes. Event IDs support duplicate detection. Failed endpoint deliveries are retried after 10 seconds, 1 minute, 10 minutes, 1 hour, and 6 hours.

Quesadilla's first increment uses the gateway instead of an inbound endpoint, so signature verification is deferred.

## OAuth and OpenID Connect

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

Exceeding a limit returns HTTP 429 with code `slow_down`. Clients should wait and retry with a ceiling.

## Library availability

The public Matador documentation shows a Rust example using `matador::prelude::*`, but the `matador` crate visible on crates.io is version `0.0.0` and does not expose that documented bot library. Quesadilla therefore implements the narrow API surface it needs directly.

An unofficial Python package named `matador-chat` exists, but it is new, has very little public history, is not affiliated with Matador, and includes selfbot functionality. It is useful as evidence that the HTTP API is reachable, but it is not a suitable dependency or implementation base for Quesadilla.

## Policy constraints relevant to Quesadilla

Matador's terms prohibit breaking rate limits, collecting other people's information in bulk, and automating normal user accounts as bots. Quesadilla should:

- use only the official bot token model
- keep message access limited to what the application needs
- avoid bulk collection or long-term storage in this scaffold
- treat tokens and interaction credentials as secrets
- honor 429 responses and explicit timeouts
