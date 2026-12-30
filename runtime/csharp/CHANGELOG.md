# Changelog

All notable changes to the Prompty C# runtime will be documented here.

## [2.2.0] — 2026-12-29

### ⚠ Behavior change: `model.id` is now required
Prompty no longer picks a default model. A call whose `.prompty` has no `model.id` (or an empty / whitespace one) now throws `ModelIdRequiredException` (kind `model_id_required`) **before any request is sent**, for every provider (OpenAI, Azure OpenAI / Foundry, Anthropic) and every API type, **including embeddings** (there is no `text-embedding-ada-002` fallback). Loading the file still succeeds; the error is raised when the prompt is called (#643). This ships as a minor release on purpose.

**How to fix your `.prompty`:** set `model.id` explicitly. For Azure OpenAI and Foundry, use your deployment name.

```yaml
model:
  id: gpt-4o-mini   # OpenAI model name, or your Azure OpenAI / Foundry deployment name
  provider: openai
```

### Changed
- Default models for OpenAI chat, agent, Responses, embedding and image calls, and the Anthropic default model, are removed (#643)
- Chat Completions now sends `reasoningEffort` as `reasoning_effort`; it was previously never sent (#643)

### Fixed
- Delegated OpenAI Responses turns commit the final assistant message to the turn transcript (#610)
- `strict: false` is honored, strict mode rejects role markers without a nonce, and nested tool-argument objects are no longer returned as raw strings (#640)
- Avoid ReDoS when stripping code fences from tool arguments (#585)
- `options.additionalProperties.stream: true` now streams, matching the other runtimes; previously only `Metadata["stream"]` did (#655)
- A single embedding input is sent as a string rather than a one-element array (spec §7.2); the return type is still `OpenAIEmbeddingCollection` (#655)
- The Anthropic agent loop sends `tool_use` and `tool_result` blocks, and replays the response's original content blocks; previously tool turns went out as empty text and the loop ran until it hit its iteration cap (#655)

### Security
- Bump YamlDotNet to patch a vulnerable dependency (#626)

## [2.1.3] — 2026-12-26

### Security
- Security hardening: endpoint trust host parsing rejects IP literals, IPv6 zone identifiers, and malformed hosts for wildcard origins, and wildcard origins now match only valid DNS hostnames (#628)

## [2.1.2] — 2026-12-16

### Security
- Security hardening: endpoint trust is validated on the connection actually executed, and `${file:}` references must resolve to regular files (#616)
- Security hardening: file reference containment fully resolves multi-hop symlinks (#615)

## [2.1.1] — 2026-12-16

### Fixed
- OpenAI Responses requests send reasoning effort as nested `reasoning.effort` instead of the flat `reasoning_effort`, which OpenAI and Foundry reject with 400 (#612)
- Turn retries no longer repeat deterministic 4xx errors; only 408, 409, 429, 5xx and connection/timeout errors are retried (#612)

## [2.1.0] — 2026-10-20
### Security
- Loader enforces spec §2.5.1 endpoint trust: a `.prompty` whose `model.connection` would send ambient credentials to a file-chosen, untrusted `endpoint`/`tokenUrl` fails with `untrusted_endpoint`. New `PromptyLoadOptions.TrustedEndpoints` option and `PROMPTY_TRUSTED_ENDPOINTS` env var.

## [2.0.0] — 2026-09-16

### Added
- §8.8 Structured Result Casting: `StructuredResult` class (Dictionary subclass) with `Cast<T>()` method
- Generic `InvokeAsync<T>()` and `InvokeAgentAsync<T>()` pipeline overloads
- §13 Agent Loop Extensions: events, cancellation, context window management, guardrails, steering, parallel tool execution
- `[Tool]` attribute and `ToolBinder.BindTools()` validation bridge
- Token and thinking streaming events
- Prompty.OpenAI package for OpenAI provider
- Prompty.Foundry package for Azure AI Foundry provider
- Prompty.Anthropic package for Anthropic/Claude provider
- Jinja2 (via Jinja2.NET) and Mustache (via Stubble) template renderers

### Changed
- Complete rewrite from v1 — new architecture with InvokerRegistry and pluggable providers
- `PromptyBuilder` fluent registration — `new PromptyBuilder().AddOpenAI()` replaces verbose `InvokerRegistry.Register*()` calls
- `outputs` schema now returns `StructuredResult` instead of `JsonElement` (backward compatible — it's a Dictionary subclass with native .NET types)

### Fixed
- Tool guardrail denial now returns synthetic result instead of throwing
- C# context summarizer extracts tool-call names from dropped messages
- OpenAI wire vector coverage now exercises audio parts, MP3 audio, and additional model options without stale legacy skips
