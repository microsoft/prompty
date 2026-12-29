package com.microsoft.prompty;

import com.microsoft.prompty.model.Agent;

/**
 * Explicit model selection shared by every provider (spec §7.0).
 *
 * <p>{@link #select} is pure: it never logs, reads the environment, or substitutes a hard-coded
 * model. {@code model.id} is required for every provider and apiType, including embeddings.
 * Executors call it at the start of every call so a missing id fails before any client, auth, or
 * URL setup.
 */
public final class ModelSelection {

  private ModelSelection() {}

  /**
   * Select the model id for a call.
   *
   * @param agent the prompt being invoked
   * @param apiType the apiType the caller requested ({@code agent} stays {@code agent})
   * @param fallbackProvider the provider to report when {@code agent.model.provider} is unset
   * @return the model id to send, verbatim
   * @throws ModelIdRequiredException when no usable id is set
   */
  public static String select(Agent agent, String apiType, String fallbackProvider) {
    String id = agent == null || agent.model == null ? null : agent.model.id;
    if (id != null && !id.trim().isEmpty()) {
      return id;
    }
    throw new ModelIdRequiredException(providerOf(agent, fallbackProvider), apiType);
  }

  /** {@link #select} for an agent that names its own provider. */
  public static String select(Agent agent, String apiType) {
    return select(agent, apiType, null);
  }

  private static String providerOf(Agent agent, String fallbackProvider) {
    String provider = agent == null || agent.model == null ? null : agent.model.provider;
    return provider == null || provider.isEmpty() ? fallbackProvider : provider;
  }
}
