# Changelog

All notable changes to the Prompty TypeScript runtime will be documented here.

## [2.1.3] — 2026-12-26

### Security
- Security hardening: endpoint trust host parsing rejects IP literals, IPv6 zone identifiers, and malformed hosts for wildcard origins, and wildcard origins now match only valid DNS hostnames (#628)

## [2.1.2] — 2026-12-16

### Security
- Security hardening: endpoint trust is validated on the connection actually executed, and `${file:}` references must resolve to regular files (#616)
- Security hardening: file reference containment fully resolves multi-hop symlinks (#615)

### Changed
- `@prompty/foundry` raises its `@azure/identity` minimum to 4.14.1 (#617)

## [2.1.1] — 2026-12-16

### Fixed
- OpenAI Responses requests send reasoning effort as nested `reasoning.effort` instead of the flat `reasoning_effort`, which OpenAI and Foundry reject with 400 (#612)
- Turn retries no longer repeat deterministic 4xx errors; only 408, 409, 429, 5xx and connection/timeout errors are retried (#612)

## [2.1.0] — 2026-10-20

### Security
- `load()` enforces spec §2.5.1 endpoint trust: a file whose connection uses ambient credentials may not target an untrusted, file-chosen `endpoint`/`tokenUrl` (`untrusted_endpoint` load error). Add origins via the `trustedEndpoints` load option or `PROMPTY_TRUSTED_ENDPOINTS`.

## [2.0.1] � 2026-10-16

### Fixed
- OpenAI Responses processor now falls back to nested completed message text when top-level `output_text` is missing or empty (#571)

## [2.0.0] — 2026-09-16

### Added
- §8.8 Structured Result Casting: `StructuredResult` type with `cast<T>()` function and optional Zod-style validators
- Typed `invoke()` and `invokeAgent()` overloads with `validator` parameter
- §13 Agent Loop Extensions: events, cancellation, context window management, guardrails, steering, parallel tool execution
- `tool()` wrapper and `bindTools()` validation bridge
- Token and thinking streaming events via `onEvent` callback
- `@prompty/anthropic` package for Anthropic/Claude provider support
- `@prompty/foundry` package for Azure AI Foundry provider support
- OpenTelemetry tracing support in `@prompty/core`

### Changed
- Complete rewrite from v1 — new architecture with pluggable providers via registry
- `outputs` schema now returns `StructuredResult` instead of plain object (backward compatible — spreads like a normal object)

### Fixed
- Output guardrail now checks all result types, not just strings
- Dead code cleanup in pipeline.ts (removed 3 unused functions, 6 unused imports)
- Package metadata now aligns all internal `@prompty/*` dependency ranges with the stable 2.0.0 release
