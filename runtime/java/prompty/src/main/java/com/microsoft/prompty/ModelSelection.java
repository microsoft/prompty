package com.microsoft.prompty;

import com.microsoft.prompty.model.Agent;

/**
 * Explicit model selection shared by every provider (spec §7.0).
 *
 * <p>{@link #select} is pure: it never logs, reads the environment, or substitutes a hard-coded
 * model, apart from the one deprecated OpenAI embedding fallback, which it reports as a warning code
 * for the caller to surface. Executors call {@link #selectAndWarn} at the start of every call so a
 * missing id fails before any client, auth, or URL setup.
 */
public final class ModelSelection {

  /** Warning code for the deprecated OpenAI embedding fallback. */
  public static final String MISSING_EMBEDDING_DEFAULT_WARNING = "model_id_missing_embedding_default";

  private static final String DEPRECATED_EMBEDDING_MODEL = "text-embedding-ada-002";

  private static final System.Logger LOGGER = System.getLogger("com.microsoft.prompty");

  private ModelSelection() {}

  /**
   * The selected model id and an optional warning code.
   *
   * @param id the model id to send, verbatim
   * @param warning a warning code to surface, or null when there is none
   */
  public record Selection(String id, String warning) {}

  /**
   * Select the model id for a call.
   *
   * @param agent the prompt being invoked
   * @param apiType the apiType the caller requested ({@code agent} stays {@code agent})
   * @param fallbackProvider the provider to report when {@code agent.model.provider} is unset
   * @throws ModelIdRequiredException when no usable id is set
   */
  public static Selection select(Agent agent, String apiType, String fallbackProvider) {
    String id = agent == null || agent.model == null ? null : agent.model.id;
    if (id != null && !id.trim().isEmpty()) {
      return new Selection(id, null);
    }
    String provider = providerOf(agent, fallbackProvider);
    if ("embedding".equals(apiType) && "openai".equals(provider)) {
      return new Selection(DEPRECATED_EMBEDDING_MODEL, MISSING_EMBEDDING_DEFAULT_WARNING);
    }
    throw new ModelIdRequiredException(provider, apiType);
  }

  /** {@link #select} for an agent that names its own provider. */
  public static Selection select(Agent agent, String apiType) {
    return select(agent, apiType, null);
  }

  /** Select the model id and surface any warning through the {@code com.microsoft.prompty} logger. */
  public static Selection selectAndWarn(Agent agent, String apiType, String fallbackProvider) {
    Selection selection = select(agent, apiType, fallbackProvider);
    if (selection.warning() != null) {
      LOGGER.log(System.Logger.Level.WARNING, warningMessage(selection.warning()));
    }
    return selection;
  }

  /** The human-readable text for a selection warning code. */
  public static String warningMessage(String code) {
    if (MISSING_EMBEDDING_DEFAULT_WARNING.equals(code)) {
      return code
          + ": model.id is not set for an OpenAI embedding call; falling back to '"
          + DEPRECATED_EMBEDDING_MODEL
          + "'. This fallback is deprecated and becomes an error in 2.3.0. Set model.id in the"
          + " .prompty frontmatter.";
    }
    return code;
  }

  private static String providerOf(Agent agent, String fallbackProvider) {
    String provider = agent == null || agent.model == null ? null : agent.model.provider;
    return provider == null || provider.isEmpty() ? fallbackProvider : provider;
  }
}
