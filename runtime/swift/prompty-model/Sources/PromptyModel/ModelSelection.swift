import Foundation

/// Explicit model selection (spec §7.0).
///
/// Every provider path (OpenAI, Azure OpenAI / Foundry, Anthropic) resolves the
/// model id through ``selectModelId(_:provider:apiType:)``. There is no
/// hard-coded default model: `model.id` is required for every apiType,
/// including embeddings.

/// Raised when a call is made without a usable `model.id` (spec §7.0).
public struct ModelIdRequiredError: Error, CustomStringConvertible, LocalizedError, Equatable {
  /// Vector-facing error kind.
  public static let kind = "model_id_required"

  public let provider: String
  public let apiType: String

  public init(provider: String, apiType: String) {
    self.provider = provider
    self.apiType = apiType
  }

  public var kind: String { Self.kind }

  public var message: String {
    "model.id is required for provider '\(provider)' apiType '\(apiType)'. "
      + "Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name)."
  }

  public var description: String { message }
  public var errorDescription: String? { message }

  /// Canonical `{kind, provider, apiType, message}` payload.
  public var payload: [String: Any] {
    ["kind": kind, "provider": provider, "apiType": apiType, "message": message]
  }
}

/// Select the model id for a call. Pure: never logs or substitutes a default.
///
/// - A non-blank `modelID` is returned verbatim (untrimmed).
/// - Anything else throws ``ModelIdRequiredError``.
public func selectModelId(_ modelID: String?, provider: String, apiType: String) throws -> String {
  if let modelID, !modelID.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
    return modelID
  }
  throw ModelIdRequiredError(provider: provider, apiType: apiType)
}
