package com.microsoft.prompty;

/**
 * Raised when a model call is made without a usable {@code model.id} (spec §7.0).
 *
 * <p>This is a configuration error rather than a provider failure, so it extends {@link
 * IllegalArgumentException}. The vector-facing kind, provider, and apiType are carried as fields so
 * callers can branch without parsing the message.
 */
public class ModelIdRequiredException extends IllegalArgumentException {

  private static final long serialVersionUID = 1L;

  /** The vector-facing error kind. */
  public static final String KIND = "model_id_required";

  private final String provider;
  private final String apiType;

  public ModelIdRequiredException(String provider, String apiType) {
    super(
        "model.id is required for provider '"
            + provider
            + "' apiType '"
            + apiType
            + "'. Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to"
            + " the deployment name).");
    this.provider = provider;
    this.apiType = apiType;
  }

  public String kind() {
    return KIND;
  }

  public String provider() {
    return provider;
  }

  public String apiType() {
    return apiType;
  }
}
