# Quesadilla native interaction surface design

Date: 2026-12-28
Status: autonomous design approved by the owner's delegation

## Goal

Expand Quesadilla from the verified v0.1.0 scaffold into a robust local foundation for a real Matador application. The foundation covers Matador's native interaction model: typed commands, interaction contexts, cards, buttons, menus, forms, suggestions, response editing and withdrawal, bounded asynchronous handling, and the narrow message API needed by applications.

The work is delivered as local, independently verified minor versions:

1. v0.2.0 — native wire model and builders.
2. v0.3.0 — typed contexts and interaction routing.
3. v0.4.0 — owned runtime hardening and message endpoints.

## Confirmed scope decisions

- Matador's documented native embed equivalent is the `card`. Quesadilla uses the Matador term `Card` in code instead of introducing a second name for the same concept.
- Discord Components V2 are not implemented. The owner clarified that the Discord documentation was a conceptual reference, not evidence that Matador exposes containers or separators.
- Matador containers, separators, media galleries, and a `components` message field are not represented in the current official web client or embedded developer documentation. They remain outside the contract until Matador documents or emits them.
- Storage is not implemented in these versions because no application behavior yet requires persistence. Creating a database abstraction now would be a hypothetical interface. The storage decision is documented below so the first persistent feature has a clear path.
- Command permission requirements (`needs`) use a stringified integer bit mask in the live wire contract. Their bit semantics are not yet evidenced, so v0.2.0 models the mask type without inventing permission constants.

## Alternatives considered

### Chosen: native interaction framework first

Build the wire model, contexts, routing, runtime ownership, and narrow message endpoints around documented Matador primitives. This directly serves the next real application feature and keeps every serialized field tied to evidence.

### Rejected for now: broad REST coverage first

Covering channels, members, roles, events, files, and server administration would expand surface area without proving the interaction model that the application will use most. Those endpoints can be added later in small vertical slices when a feature needs them.

### Rejected for now: storage implementation first

Adding SQLite/PostgreSQL pools, migrations, and repository traits before a persistent feature exists would create unused abstractions and a large verification burden. The storage contract is fixed as a decision, not as dead code.

## v0.2.0 — native wire model and builders

### New and reorganized modules

`src/matador/` keeps ownership of external wire formats. The existing small modules are split by behavior as they grow:

```text
src/matador/
  client.rs                  authenticated transport and current narrow endpoints
  commands/
    mod.rs                   command exports
    definition.rs            command definitions and command kinds
    option.rs                command options and option kinds
  components/
    mod.rs                   component exports and component id validation
    card.rs                  cards and card fields
    button.rs                action and link buttons
    menu.rs                  menus and menu choices
    form.rs                  forms and form fields
  interactions/
    mod.rs                   interaction exports
    response.rs              interaction response composition and validation
    token.rs                 redacted interaction token
```

### Wire contracts

Commands support:

- `chat` slash commands and context-menu commands of kind `message` or `person`
- options of kind `text`, `number`, `flag`, `person`, `channel`, or `role`
- optional `required`, `choices`, and `suggest` fields
- optional permission masks in the evidenced stringified integer representation, without invented bit-name constants
- omission of the default `chat` kind to preserve the proven registration payload shape

Cards support the evidenced fields `title`, `text`, `url`, `color`, `fields`, `footer`, and `picture`; card fields use `name` and `value`. A card color is validated as `#` followed by six hexadecimal digits. A live disposable-message probe confirmed that Matador accepts exactly that color shape and rejects named or three-digit colors. The output-only `preview` flag is not accepted as an input contract.

Buttons are a closed wire enum:

- action buttons: `id`, `label`, optional `main`
- link buttons: `label`, `url`

This prevents an invalid button that contains both an action id and a link URL. Link URLs must use HTTP or HTTPS and must not contain credentials.

Menus support `id`, `hint`, and `choices`; choices use `value` and `label`. Forms support `id`, `title`, and `fields`; form fields use `id`, `label`, and optional `long`. Menus are validated locally for the observed 1-to-25-choice range, and cards for the observed requirement of a title, text, picture, or fields. Component identifiers are non-empty strings without control characters. Colons remain valid because Matador uses the part after a colon as a component argument.

Interaction responses support the documented fields:

- `content`
- `cards` — at most 10
- `buttons` — at most 25
- `menus` — at most 5
- `private`
- `wait`
- `update`
- `form`
- `choices` for suggestions, represented as a list of strings

The documented component count limits are validated before a response is serialized for transport. False boolean flags are omitted so payloads stay minimal.

### Verification for v0.2.0

Serialization tests compare against the documented JSON shapes and the live-observed normalized message shape. Failure tests cover invalid colors, link URLs with credentials or non-HTTP schemes, invalid component ids, and component count violations. Existing `/ping` and `/about` wire payloads remain unchanged except for internally stronger typing.

## v0.3.0 — typed contexts and interaction routing

### Interaction parsing

`InteractionEvent` is extended at the boundary with:

- `kind`, forward-compatibly classified as `chat`, `message`, `person`, `button`, `menu`, `form`, `suggest`, or `unknown`
- `name`
- normalized `options`
- `values`
- optional contextual ids for channel, server, person, and message when present

Matador does not currently document the exact representation of interaction options. The boundary therefore accepts both observed plausible shapes without exposing either as a wide application type:

- an object mapping option names to scalar values
- an array of objects with `name` or `id` plus `value`

The normalized application representation is deterministic and typed. Scalar values are text, number, or boolean; explicit null entries mean absence and are omitted. Repeated option names in the array representation are rejected instead of overwriting earlier values. Person, channel, and role ids remain text at the wire boundary and are parsed as `MatadorId` only by typed context accessors. Unknown non-scalar values are rejected at the boundary rather than silently coerced.

Contextual ids are extracted defensively from either direct `*_id` fields or nested objects with an `id` field. Malformed optional context is ignored without rejecting the interaction. Missing context remains `None`; absent context is never replaced with a fake id.

### Context object

`InteractionContext` is a small read-only view over an `InteractionEvent`. It provides:

- interaction kind and name
- typed option accessors (`text`, `number`, `flag`, `matador_id`)
- selected menu values
- contextual ids when present
- the component argument after the first colon
- predicates for command, component, and suggestion interactions

The context contains no client and performs no I/O, so routing decisions remain testable without network access.

### Router

`InteractionRouter` owns async handlers registered by exact interaction kind and name. Command interactions (`chat`, `message`, and `person`) use command handlers. Component interactions use separate button, menu, form, and suggest handler maps. A component handler registered for `vote` also receives `vote:yes` and `vote:no`; exact registrations win over prefix registrations. Unknown or unsupported interactions produce a private response.

Handlers return an `InteractionResponse`. They do not answer through the context themselves, which prevents double answers in the normal path.

### Showcase vertical slice

A server-scoped `/showcase` command exercises the native model end to end:

- a card with fields and a color
- an action button that updates the originating message
- a button that opens a form
- a menu whose selected values are echoed privately
- form submission routing through typed options

The command is a scaffold diagnostic, not a product feature. It is small enough to remove or replace when the real application arrives.

## v0.4.0 — owned runtime hardening and message endpoints

### Bounded interaction runtime

`InteractionWorkers` owns a bounded worker pool and a bounded queue. The initial policy is eight workers and sixty-four queued interactions. This is intentionally conservative for a scaffold: it bounds memory and outbound concurrency while keeping `/ping` effectively instantaneous. If the queue is full, the gateway applying backpressure is safer than unbounded spawning; no interaction task is detached from an owner.

Each received interaction is stamped with its arrival instant. The total local interaction budget is 4.5 seconds, leaving 500 milliseconds of margin inside Matador's five-second deadline. One second of that budget is reserved for the answer request. Handlers are cancelled when their remaining budget expires. Expired interactions are logged and not retried, because a late retry cannot repair the deadline.

A panicking handler is isolated at the job boundary: the failure is logged, that interaction is dropped, and the worker continues with later work. This is availability isolation, not a reason to treat panics as normal control flow.

When the bot shuts down, the worker owner closes submission, waits up to one second for in-flight work, and then aborts remaining tasks through the owned `JoinSet` path. The gateway remains the owner of the socket.

### Interaction follow-up methods

The REST client gains:

- `PATCH /interactions/{id}/{token}` to edit an answer
- `DELETE /interactions/{id}/{token}` to withdraw an answer

These methods use the same token-redaction and URL-encoding rules as interaction answers. They do not use the short first-answer policy because they are follow-up operations within Matador's fifteen-minute `wait` window rather than initial five-second answers.

### Message surface

A separate `MessagePayload` wire type represents channel messages. It shares card, button, and menu types but does not reuse `InteractionResponse`, because message payloads do not have interaction-only fields such as `private`, `wait`, `update`, `form`, or `choices`.

The REST client gains the narrow documented operations:

- `POST /channels/{channel}/messages`
- `PATCH /channels/{channel}/messages/{message}`
- `DELETE /channels/{channel}/messages/{message}`

The send path applies a local per-channel sliding-window limiter for the documented 10 messages per 8 seconds. The limiter is owned by `MatadorClient`; it is not global mutable state. It shapes only channel message sends, not deadline-sensitive interaction answers. The wider 1000-requests-per-20-seconds bot budget continues to use server `429` signals with bounded retries for safe or idempotent operations because proactive global accounting would add complexity without helping the current traffic profile. Non-idempotent `POST` creation requests are not retried blindly after a server response, because the server cannot provide an idempotency key for them.

## Storage decision

No storage code is added in v0.2.0–v0.4.0. When the first real persistent feature appears, the default implementation path is:

- SQLx with migrations committed in the repository
- SQLite for local development and tests
- PostgreSQL for shared or production deployments
- a narrow repository module named after the feature, not a generic storage manager
- backend-specific SQL only where the dialect requires it; no portability abstraction before a second real backend need exists
- database URLs and credentials outside source control, with redacted diagnostics

This keeps the storage decision explicit without shipping dead abstractions.

## Security constraints

- Bot tokens and interaction tokens remain redacted from `Debug` output and are never written to documentation, tests, logs, or errors.
- Redirects are never followed with credentials.
- Link buttons reject non-HTTP(S) URLs and URLs containing credentials.
- Response bodies, gateway messages, and gateway frames remain bounded.
- Component count limits are enforced locally before transport.
- Interaction-token URL path segments are encoded and never included in typed error values.
- Storage credentials remain future configuration secrets, not repository content.

## Performance constraints

- `/ping` remains a static, allocation-light path.
- Interaction handling is bounded rather than sequential, but never unbounded.
- The interaction deadline is enforced as one end-to-end budget rather than separate unconnected timeouts.
- Component builders are zero-cost type wrappers over the exact serialized structures; they do not perform network or database work.
- Local per-channel rate limiting prevents predictable burst rejection for message sends.

## Testing strategy

Unit tests cover:

- component construction, validation, and exact JSON serialization
- command definitions and option serialization
- interaction option normalization in both accepted wire shapes
- typed context accessors and component-argument extraction
- routing precedence, prefix matching, unknown interactions, and suggestion routing
- rate-limit window behavior under controlled Tokio time
- worker deadline and bounded-concurrency behavior without real network access

Contract tests using `wiremock` cover:

- response bodies containing cards, buttons, menus, forms, flags, and suggestions
- interaction edit and withdraw methods
- message send, edit, and delete paths
- URL encoding of interaction tokens
- absence of token material in errors
- unchanged registration behavior for server-scoped commands

The existing gateway loopback tests remain authoritative for socket timeouts and reconnect behavior.

Verification commands for every version:

```text
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo build
cargo audit
```

## Completion criteria

The expansion is complete for this run when:

1. v0.2.0, v0.3.0, and v0.4.0 each have a changelog entry and a separate Conventional Commit.
2. Every version passes the full verification command set before the next version begins.
3. `/ping` and `/about` remain available and server-scoped.
4. `/showcase` demonstrates the native card/button/menu/form model without using Discord CV2 concepts.
5. No database code exists solely for hypothetical use; the storage decision is documented instead.
6. No secrets, live tokens, or probe artifacts are present in git or in predictable project documentation.
