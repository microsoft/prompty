/**
 * Explicit model selection shared by every provider (spec §7.0).
 *
 * `agent.model.id` is required and sent verbatim. The only exception is a
 * deprecated OpenAI-provider embedding fallback that is removed in 2.3.0.
 *
 * @module
 */

import type { Agent } from "../model/agent.js";

/** Warning code surfaced when the deprecated embedding fallback is used. */
export const MODEL_ID_MISSING_EMBEDDING_DEFAULT =
  "model_id_missing_embedding_default";

const DEPRECATED_OPENAI_EMBEDDING_MODEL = "text-embedding-ada-002";

/** Result of {@link selectModelId}. */
export interface ModelSelection {
  /** The model id (or deployment name) to send to the provider. */
  id: string;
  /** Warning code when a deprecated fallback was used, otherwise `null`. */
  warning: string | null;
}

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
 * Select the model id for a call. Pure: never logs. Throws
 * {@link ModelIdRequiredError} when no id is available.
 *
 * @param defaultProvider - provider assumed when `agent.model.provider` is unset.
 */
export function selectModelId(
  agent: Agent,
  apiType: string,
  defaultProvider = "openai",
): ModelSelection {
  const id = agent.model?.id;
  if (typeof id === "string" && id.trim() !== "") {
    return { id, warning: null };
  }
  const provider = agent.model?.provider || defaultProvider;
  if (apiType === "embedding" && provider === "openai") {
    return {
      id: DEPRECATED_OPENAI_EMBEDDING_MODEL,
      warning: MODEL_ID_MISSING_EMBEDDING_DEFAULT,
    };
  }
  throw new ModelIdRequiredError(provider, apiType);
}

/**
 * Select the model id at the start of a provider call and surface any
 * deprecation warning through the platform's native warning channel.
 */
export function resolveModelIdForCall(
  agent: Agent,
  apiType: string,
  defaultProvider = "openai",
): string {
  const { id, warning } = selectModelId(agent, apiType, defaultProvider);
  if (warning === MODEL_ID_MISSING_EMBEDDING_DEFAULT) {
    emitDeprecation(
      `[${warning}] model.id is not set for an OpenAI embedding call; falling back to ` +
        `'${id}'. This fallback becomes an error (model_id_required) in 2.3.0. Set model.id.`,
      warning,
    );
  }
  return id;
}

function emitDeprecation(message: string, code: string): void {
  if (
    typeof process !== "undefined" &&
    typeof process.emitWarning === "function"
  ) {
    process.emitWarning(message, { type: "DeprecationWarning", code });
  } else {
    console.warn(message);
  }
}
