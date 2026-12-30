# Changelog

All notable changes to the Prompty TypeScript runtime will be documented here.

## [2.2.0] — 2026-12-29

### ⚠ Behavior change: `model.id` is now required
Prompty no longer picks a default model. A call whose `.prompty` has no `model.id` (or an empty / whitespace one) now throws `ModelIdRequiredError` (kind `model_id_required`) **before any request is sent**, for every provider (OpenAI, Azure OpenAI / Foundry, Anthropic) and every API type, **including embeddings** (there is no `text-embedding-ada-002` fallback). Loading the file still succeeds; the error is raised when the prompt is called (#643). This ships as a minor release on purpose.

**How to fix your `.prompty`:** set `model.id` explicitly. For Azure OpenAI and Foundry, use your deployment name.

```yaml
model:
  id: gpt-4o-mini   # OpenAI model name, or your Azure OpenAI / Foundry deployment name
  provider: openai
```

### Changed
- Default models for OpenAI chat, agent, Responses, embedding and image calls, and the Anthropic default model, are removed (#643)

### Fixed
- Delegated OpenAI Responses turns commit the final assistant message to the turn transcript (#610)
- Strict-mode `preRender` keeps authored role attributes, with the nonce appended last (#640)
- Nunjucks renderer follows Jinja2 truthiness and filter coercion: empty lists and maps are falsy (#584)
- Avoid ReDoS when stripping code fences from tool arguments (#585)
- `@prompty/anthropic` ESM build loads `@anthropic-ai/sdk` with a dynamic `import()` instead of failing with `Dynamic require of "@anthropic-ai/sdk"` (#655)
- Embedding calls send each message's text as one input and skip messages without text; previously empty strings or per-part inputs were sent (#655)
- Anthropic tool turns replay the response's original content blocks, so `thinking` blocks (with signatures) and interleaved text are no longer dropped (#655)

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
