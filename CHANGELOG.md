# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.3.0] - 2026-12-28

### Added

- Typed interaction event parsing for command options, menu values, and optional contextual channel, server, person, and message ids.
- Defensive normalization of interaction options from object or array wire shapes, with scalar-only values and explicit null-as-absence handling.
- `InteractionContext` read model with typed option accessors, contextual ids, component arguments, and interaction-kind predicates.
- Async `InteractionRouter` with command, button, menu, form, and suggestion handler registration, exact routing, and colon-prefix component routing.
- `/showcase` scaffold command demonstrating native cards, action and link buttons, menus, forms, suggestions, and in-place updates.

### Changed

- Unknown or unsupported interactions now use interaction-neutral private error wording.
- Gateway interaction payloads are boxed to keep gateway event representations compact as interaction data grows.

## [0.2.0] - 2026-12-28

### Added

- Native Matador wire types and builders for cards, card colors, card pictures, action and link buttons, menus, choices, forms, and form fields.
- Command definitions for chat, message-context, and person-context commands, typed option kinds, suggestions, choices, and stringified permission masks.
- Full interaction response composition for content, cards, buttons, menus, forms, suggestions, privacy, wait, and update flags.
- Local validation for documented or live-observed component limits, card content, menu choice counts, link URL schemes, credentials in URLs, component identifiers, and card color shape.
- Research notes and design amendments from disposable live probes of Matador's native component behavior.

### Changed

- Interaction responses are validated before transport, including the documented maximum counts of 10 cards, 25 buttons, and 5 menus.

## [0.1.0] - 2026-12-28

### Added

- Initial Rust scaffold for a Matador application bot.
- Typed configuration, Matador REST client, WebSocket gateway listener, command router, `/ping` and `/about` commands.
- Contract and unit tests for configuration, routing, gateway events, and Matador API requests.
