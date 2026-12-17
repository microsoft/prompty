import Foundation
import PromptyModel

/// Loader-side wiring for endpoint trust (spec §2.5.1).
///
/// The classification and origin matching live in `PromptyModel.EndpointTrust`;
/// this extracts the RAW `model.connection` and maps a rejection onto
/// `LoadError.untrustedEndpoint`. Whole-value `${file:}` references for `model`
/// and `model.connection` are read once, with the same containment as reference
/// resolution, and inlined into `data` so the trust check and the load use the
/// same content.
enum EndpointTrustCheck {

  static func check(
    _ data: inout [String: Any], agentDirectory: URL, allowedRoots: [URL], trustedEndpoints: [String]
  ) throws {
    let connection = try EndpointTrust.inlineRawConnection(
      &data,
      resolveFile: { reference, key in
        try References.resolveFile(
          reference, key: key, agentDirectory: agentDirectory, allowedRoots: allowedRoots)
      },
      chainedReference: { reference, key in
        LoadError.fileReference(
          path: reference,
          detail: "File reference '\(reference)' for key '\(key)' must not itself be a ${file:...} reference")
      })
    do {
      try EndpointTrust.checkConnection(connection, trustedEndpoints: trustedEndpoints)
    } catch let error as PromptyLoadError {
      throw LoadError.untrustedEndpoint(error.message)
    }
  }
}
