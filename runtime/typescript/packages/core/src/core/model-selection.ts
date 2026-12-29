/**
 * Explicit model selection shared by every provider (spec §7.0).
 *
 * `agent.model.id` is required for every provider and apiType (including
 * embeddings) and is sent verbatim.
 *
 * @module
 */

import type { Agent } from "../model/agent.js";

/** Raised when a call is made without a usable `model.id`. */
export class ModelIdRequiredError extends Error {
  readonly kind = "model_id_required" as const;
  readonly provider: string;
  readonly apiType: string;

  constructor(provider: string, apiType: string) {
    super(
      `model.id is required for provider '${provider}' apiType '${apiType}'. ` +
        "Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name).",
    );
    this.name = "ModelIdRequiredError";
    this.provider = provider;
    this.apiType = apiType;
  }

  /** Canonical payload for `expectedError` conformance. */
  get typraVector(): Record<string, unknown> {
    return {
      kind: this.kind,
      provider: this.provider,
      apiType: this.apiType,
      message: this.message,
    };
  }
}

/**
 * Return the model id for a call. Throws {@link ModelIdRequiredError} when no
 * id is available.
 *
 * @param defaultProvider - provider assumed when `agent.model.provider` is unset.
 */
export function selectModelId(
  agent: Agent,
  apiType: string,
  defaultProvider = "openai",
): string {
  const id = agent.model?.id;
  if (typeof id === "string" && id.trim() !== "") {
    return id;
  }
  throw new ModelIdRequiredError(
    agent.model?.provider || defaultProvider,
    apiType,
  );
}
