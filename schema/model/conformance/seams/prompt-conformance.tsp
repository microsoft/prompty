import "@typra/emitter";

using Prompty.Conformance.Vectors;
namespace Prompty.Conformance.Seams;

/**
 * Conformance-only seam that hosts enforced prompt-pipeline behavior vectors:
 * Jinja truthiness through the configured renderer, strict-mode role-marker
 * protection through the real prepare pipeline (render + pre-render nonce +
 * parse), and resilient tool-argument parsing (spec §9.8).
 *
 * The typed Renderer/Parser rails only smoke-check that an implementation is
 * attached; these operations run through the enforced vector runner so every
 * runtime must produce the expected observable result.
 */
interface PromptConformance {
  @doc("Render a template through the agent's configured renderer and return the rendered text")
  @vector(PromptRenderVectors)
  render(input: unknown): unknown;

  @doc("Run the real prepare pipeline (render, strict pre-render, parse) and return normalized messages")
  @vector(PrepareVectors)
  prepare(input: unknown): unknown;

  @doc("Parse raw model-emitted tool-call arguments with the resilient JSON strategy chain")
  @vector(ToolArgumentVectors)
  parseToolArguments(input: unknown): unknown;

  @doc("Run the real top-level invoke pipeline (prepare, provider executor, provider processor) against a stubbed provider transport and return the request body sent plus the final result")
  @vector(InvokeVectors)
  invoke(input: unknown): unknown;
}
