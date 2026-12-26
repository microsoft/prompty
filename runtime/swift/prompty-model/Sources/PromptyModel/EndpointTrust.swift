import Foundation

/// Endpoint trust — keep ambient credentials on host-approved destinations (spec §2.5.1).
///
/// A `.prompty` file is untrusted input. When its connection carries no
/// file-supplied credential, executors fall back to ambient credentials
/// (Azure identity tokens, `*_API_KEY` env vars). This decides whether the
/// file-chosen destination may receive them.
public enum EndpointTrust {
  /// Comma-separated list of extra trusted origins supplied by the host environment.
  public static let trustedEndpointsEnv = "PROMPTY_TRUSTED_ENDPOINTS"

  /// First-party provider origins trusted without host configuration.
  public static let builtinTrustedEndpoints: [String] = [
    "https://api.openai.com",
    "https://api.anthropic.com",
    "https://*.openai.azure.com",
    "https://*.services.ai.azure.com",
    "https://*.cognitiveservices.azure.com",
    "https://login.microsoftonline.com",
  ]

  private static let defaultPorts: [String: Int] = ["http": 80, "https": 443]
  private static let credentialKeys: [String: String] = ["key": "apiKey"]
  private static let destinationKeys = ["endpoint", "tokenUrl"]

  /// Return `true` if `url`'s origin matches a built-in, host, or env trusted origin.
  public static func isTrusted(_ url: String, trustedEndpoints: [String] = []) -> Bool {
    let entries = trustedEntries(trustedEndpoints)
    if entries.contains("*") { return true }
    guard let target = origin(url) else { return false }
    for entry in entries {
      guard let allowed = origin(entry), allowed.scheme == target.scheme, allowed.port == target.port else {
        continue
      }
      if allowed.host.hasPrefix("*.") {
        if isDNSHostname(target.host) && target.host.hasSuffix(String(allowed.host.dropFirst())) { return true }
      } else if allowed.host == target.host {
        return true
      }
    }
    return false
  }

  /// Throw `untrusted_endpoint` if ambient credentials could reach a file-chosen, untrusted destination.
  ///
  /// `connection` is the RAW (unresolved) `model.connection` mapping.
  public static func checkConnection(_ connection: Any?, trustedEndpoints: [String] = []) throws {
    guard let connection = connection as? [String: Any] else { return }
    if connection["kind"] as? String == "reference" { return }
    if fileSuppliedCredential(connection) { return }
    for key in destinationKeys {
      guard let destination = fileControlledDestination(connection[key]),
        !isTrusted(destination, trustedEndpoints: trustedEndpoints)
      else { continue }
      throw PromptyLoadError(
        kind: "untrusted_endpoint",
        message: "Connection \(key) '\(destination)' is not trusted to receive ambient credentials. "
          + "Set the \(key) via ${env:VAR}, add its origin to trustedEndpoints or "
          + "\(trustedEndpointsEnv), or use 'kind: reference'.")
    }
  }

  /// Return the path of a whole-value `${file:...}` reference, else `nil`.
  public static func fileReferenceTarget(_ value: Any?, trimming: Bool = false) -> String? {
    guard var string = value as? String else { return nil }
    if trimming { string = string.trimmingCharacters(in: .whitespacesAndNewlines) }
    guard isReference(string) else { return nil }
    let inner = String(string.dropFirst(2).dropLast())
    guard let colon = inner.firstIndex(of: ":"), inner[..<colon].lowercased() == "file" else { return nil }
    return String(inner[inner.index(after: colon)...])
  }

  /// Return the unresolved `model.connection` after inlining whole-value `${file:}` references.
  ///
  /// Whole-value `${file:}` references for `model` and `model.connection` are read
  /// exactly once and their parsed content replaces the reference in `data`, so the
  /// trust check and reference resolution see the same content.
  ///
  /// `resolveFile(reference, key)` loads the file (throwing if it is missing or not
  /// permitted); `chainedReference(reference, key)` builds the error thrown when the
  /// loaded content is itself a whole-value `${file:}` reference.
  public static func inlineRawConnection(
    _ data: inout [String: Any],
    resolveFile: (_ reference: String, _ key: String) throws -> Any,
    chainedReference: (_ reference: String, _ key: String) -> Error
  ) throws -> Any? {
    func follow(_ value: Any, key: String) throws -> Any {
      guard let reference = fileReferenceTarget(value) else { return value }
      let content = try resolveFile(reference, key)
      if fileReferenceTarget(content, trimming: true) != nil {
        throw chainedReference(reference, key)
      }
      return content
    }
    guard let rawModel = data["model"] else { return nil }
    let model = try follow(rawModel, key: "model")
    data["model"] = model
    guard var modelMap = model as? [String: Any], let rawConnection = modelMap["connection"] else { return nil }
    let connection = try follow(rawConnection, key: "connection")
    modelMap["connection"] = connection
    data["model"] = modelMap
    return connection
  }

  // MARK: - Internals

  static func environmentValue(_ name: String) -> String? {
    if promptyEnvironmentOverrides.keys.contains(name) {
      return promptyEnvironmentOverrides[name] ?? nil
    }
    return ProcessInfo.processInfo.environment[name]
  }

  private static func trustedEntries(_ trustedEndpoints: [String]) -> [String] {
    var entries = builtinTrustedEndpoints + trustedEndpoints
    entries.append(
      contentsOf: (environmentValue(trustedEndpointsEnv) ?? "").split(separator: ",", omittingEmptySubsequences: false)
        .map(String.init))
    return entries.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
  }

  private static func isReference(_ value: String) -> Bool {
    value.hasPrefix("${") && value.hasSuffix("}")
  }

  private static func fileSuppliedCredential(_ connection: [String: Any]) -> Bool {
    // Only the credential field the declared kind actually consumes counts; any other kind is ambient.
    guard let kind = connection["kind"] as? String, let key = credentialKeys[kind],
      let value = connection[key] as? String
    else { return false }
    // Blank keys count as absent: executors that trim fall back to ambient credentials.
    return !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !isReference(value)
  }

  /// Return the effective destination if the file chose it, else `nil`.
  private static func fileControlledDestination(_ value: Any?) -> String? {
    guard let value, !(value is NSNull) else { return nil }
    guard let string = value as? String else { return "\(value)" }
    if isReference(string) {
      let inner = String(string.dropFirst(2).dropLast())
      let parts = inner.split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false)
      if parts[0].lowercased() == "env" {
        let rest = parts.count > 1 ? String(parts[1]) : ""
        let pieces = rest.split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false)
        let name = String(pieces[0])
        if environmentValue(name) != nil { return nil }
        let fallback = pieces.count > 1 ? String(pieces[1]) : ""
        return fallback.isEmpty ? nil : fallback
      }
    }
    return string
  }

  struct Origin: Equatable {
    let scheme: String
    let host: String
    let port: Int
  }

  /// Return `(scheme, host, port)` for an absolute http(s) URL, else `nil`.
  ///
  /// Mirrors Python's `urllib.parse.urlsplit` so every runtime classifies the same strings alike.
  static func origin(_ url: String) -> Origin? {
    // HTTP clients treat '\' as '/', so parsers disagree on the host; reject outright.
    if url.contains("\\") { return nil }
    let trimmed = url.trimmingCharacters(in: .whitespacesAndNewlines)
    let text = String(String.UnicodeScalarView(trimmed.unicodeScalars.filter { !"\t\r\n".unicodeScalars.contains($0) }))
    guard let colon = text.firstIndex(of: ":") else { return nil }
    let rawScheme = text[..<colon]
    guard let first = rawScheme.first, first.isASCII, first.isLetter,
      rawScheme.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || "+-.".contains($0)) })
    else { return nil }
    let scheme = rawScheme.lowercased()
    guard let defaultPort = defaultPorts[scheme] else { return nil }

    let rest = text[text.index(after: colon)...]
    guard rest.hasPrefix("//") else { return nil }
    let afterSlashes = rest.dropFirst(2)
    let netloc = afterSlashes.prefix { $0 != "/" && $0 != "?" && $0 != "#" }

    var hostinfo = Substring(netloc)
    if let at = netloc.lastIndex(of: "@") {
      hostinfo = netloc[netloc.index(after: at)...]
    }
    let hostname: Substring
    var portText: Substring
    if hostinfo.hasPrefix("[") {
      let bracketed = hostinfo.dropFirst()
      guard let close = bracketed.firstIndex(of: "]") else { return nil }
      hostname = bracketed[..<close]
      let tail = bracketed[bracketed.index(after: close)...]
      if tail.isEmpty {
        portText = ""
      } else {
        guard tail.first == ":" else { return nil }
        portText = tail.dropFirst()
      }
      guard isIPv6Literal(hostname) else { return nil }
    } else {
      if hostinfo.contains("[") || hostinfo.contains("]") { return nil }
      if let portColon = hostinfo.firstIndex(of: ":") {
        hostname = hostinfo[..<portColon]
        portText = hostinfo[hostinfo.index(after: portColon)...]
      } else {
        hostname = hostinfo
        portText = ""
      }
      guard isRegName(hostname) else { return nil }
    }

    var port = defaultPort
    if !portText.isEmpty {
      guard portText.allSatisfy({ $0.isASCII && $0.isNumber }), let parsed = Int(portText), parsed <= 65535 else {
        return nil
      }
      port = parsed
    }
    let host = hostname.lowercased()
    guard !host.isEmpty else { return nil }
    return Origin(scheme: scheme, host: host, port: port)
  }

  /// True for an optional `*.` prefix followed by ASCII `[A-Za-z0-9._-]` (spec §2.5.1).
  static func isRegName(_ host: Substring) -> Bool {
    let name = host.hasPrefix("*.") ? host.dropFirst(2) : host
    return !name.isEmpty && name.unicodeScalars.allSatisfy { isASCIIAlnum($0) || ".-_".unicodeScalars.contains($0) }
  }

  /// True if a wildcard may match `host`: DNS labels only, never an IP literal.
  static func isDNSHostname(_ host: String) -> Bool {
    let labels = host.split(separator: ".", omittingEmptySubsequences: false)
    for label in labels {
      guard let first = label.unicodeScalars.first, let last = label.unicodeScalars.last,
        first != "-", last != "-",
        label.unicodeScalars.allSatisfy({ ("a"..."z").contains($0) || ("0"..."9").contains($0) || $0 == "-" })
      else { return false }
    }
    guard let lead = labels.last?.unicodeScalars.first else { return false }
    return ("a"..."z").contains(lead)
  }

  /// True for an RFC 4291 IPv6 address (optionally ending in dotted IPv4) without a zone id.
  static func isIPv6Literal(_ text: Substring) -> Bool {
    guard text.contains(":"), !text.contains("%") else { return false }
    let halves = text.components(separatedBy: "::")
    guard halves.count <= 2 else { return false }
    var groups = 0
    for (index, half) in halves.enumerated() {
      if half.isEmpty { continue }
      let parts = half.split(separator: ":", omittingEmptySubsequences: false)
      for (partIndex, part) in parts.enumerated() {
        let isLast = index == halves.count - 1 && partIndex == parts.count - 1
        if isLast && part.contains(".") {
          let octets = part.split(separator: ".", omittingEmptySubsequences: false)
          guard octets.count == 4,
            octets.allSatisfy({ !$0.isEmpty && $0.count <= 3 && $0.allSatisfy { $0.isASCII && $0.isNumber } && Int($0)! <= 255 })
          else { return false }
          groups += 2
        } else {
          guard (1...4).contains(part.count), part.unicodeScalars.allSatisfy({ isASCIIHex($0) }) else { return false }
          groups += 1
        }
      }
    }
    return halves.count == 2 ? groups < 8 : groups == 8
  }

  private static func isASCIIAlnum(_ s: Unicode.Scalar) -> Bool {
    ("a"..."z").contains(s) || ("A"..."Z").contains(s) || ("0"..."9").contains(s)
  }

  private static func isASCIIHex(_ s: Unicode.Scalar) -> Bool {
    ("0"..."9").contains(s) || ("a"..."f").contains(s) || ("A"..."F").contains(s)
  }
}
