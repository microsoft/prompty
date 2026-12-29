import Foundation

/// Explicit model selection (spec §7.0).
///
/// Every provider path (OpenAI, Azure OpenAI / Foundry, Anthropic) resolves the
/// model id through ``selectModelId(_:provider:apiType:)``. There is no
/// hard-coded default model except the deprecated OpenAI embedding fallback.

/// Warning code surfaced when an OpenAI embedding call omits `model.id`.
public let modelIdMissingEmbeddingDefaultWarning = "model_id_missing_embedding_default"

/// Deprecated OpenAI embedding fallback; removed in 2.3.0.
let deprecatedOpenAIEmbeddingModel = "text-embedding-ada-002"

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

/// The resolved model id plus an optional deprecation warning code.
public struct ModelSelection: Equatable {
  public let id: String
  public let warning: String?

  public init(id: String, warning: String? = nil) {
    self.id = id
    self.warning = warning
  }

  /// Warning codes as a list (empty when none).
  public var warnings: [String] { warning.map { [$0] } ?? [] }
}

/// Select the model id for a call. Pure: never emits the warning itself.
///
/// - A non-blank `modelID` is returned verbatim (untrimmed).
/// - OpenAI `embedding` with a missing id falls back to `text-embedding-ada-002`
///   with the ``modelIdMissingEmbeddingDefaultWarning`` code (deprecated).
/// - Anything else throws ``ModelIdRequiredError``.
public func selectModelId(_ modelID: String?, provider: String, apiType: String) throws -> ModelSelection {
  if let modelID, !modelID.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
    return ModelSelection(id: modelID)
  }
  if apiType == "embedding" && provider == "openai" {
    return ModelSelection(id: deprecatedOpenAIEmbeddingModel, warning: modelIdMissingEmbeddingDefaultWarning)
  }
  throw ModelIdRequiredError(provider: provider, apiType: apiType)
}

/// Caller-visible channel for model-selection deprecation warnings.
///
/// Defaults to writing to standard error. Hosts may replace ``handler`` to route
/// warnings into their own logging.
public enum ModelSelectionWarnings {
  public typealias Handler = @Sendable (_ code: String, _ message: String) -> Void

  private static let lock = NSLock()
  nonisolated(unsafe) private static var current: Handler = defaultHandler

  public static let defaultHandler: Handler = { _, message in
    FileHandle.standardError.write(Data("warning: \(message)\n".utf8))
  }

  public static var handler: Handler {
    get {
      lock.lock()
      defer { lock.unlock() }
      return current
    }
    set {
      lock.lock()
      defer { lock.unlock() }
      current = newValue
    }
  }

  /// Human-readable text for a warning code.
  public static func message(for code: String) -> String {
    switch code {
    case modelIdMissingEmbeddingDefaultWarning:
      return "\(code): model.id is missing for an OpenAI embedding call; falling back to "
        + "'\(deprecatedOpenAIEmbeddingModel)'. This fallback is deprecated and becomes an error "
        + "(model_id_required) in 2.3.0 — set model.id in the .prompty frontmatter."
    default:
      return code
    }
  }

  /// Emit the selection's warning, if any, through ``handler``.
  public static func emit(_ selection: ModelSelection) {
    guard let code = selection.warning else { return }
    handler(code, message(for: code))
  }
}
