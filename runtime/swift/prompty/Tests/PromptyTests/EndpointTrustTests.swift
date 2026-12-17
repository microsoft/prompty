import Foundation
import PromptyModel
import XCTest

@testable import Prompty

#if canImport(Darwin)
  import Darwin
#elseif canImport(Glibc)
  import Glibc
#endif

/// Endpoint trust (spec §2.5.1): ambient credentials only go to host-approved destinations.
final class EndpointTrustTests: XCTestCase {

  private var directory: URL!
  private var savedEnv: [String: String?] = [:]

  override func setUpWithError() throws {
    directory = FileManager.default.temporaryDirectory
      .appendingPathComponent("prompty_trust_\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    setEnv(EndpointTrust.trustedEndpointsEnv, nil)
  }

  override func tearDownWithError() throws {
    References.fileReadHook = nil
    for (key, value) in savedEnv { Env.set(key, value) }
    savedEnv = [:]
    try? FileManager.default.removeItem(at: directory)
  }

  private func setEnv(_ key: String, _ value: String?) {
    if !savedEnv.keys.contains(key) {
      savedEnv.updateValue(ProcessInfo.processInfo.environment[key], forKey: key)
    }
    Env.set(key, value)
  }

  @discardableResult
  private func write(_ connection: String, name: String = "t.prompty") throws -> String {
    let path = directory.appendingPathComponent(name)
    try "---\nname: t\nmodel:\n  id: gpt-4\n  connection:\n\(connection)\n---\nHello\n"
      .write(to: path, atomically: true, encoding: .utf8)
    return path.path
  }

  private func assertUntrusted(
    _ body: @autoclosure () throws -> Agent, contains fragment: String = "not trusted",
    file: StaticString = #filePath, line: UInt = #line
  ) {
    XCTAssertThrowsError(try body(), file: file, line: line) { error in
      guard case .untrustedEndpoint(let message) = error as? LoadError else {
        return XCTFail("expected LoadError.untrustedEndpoint, got \(error)", file: file, line: line)
      }
      XCTAssertTrue(message.contains(fragment), "'\(message)' lacks '\(fragment)'", file: file, line: line)
    }
  }

  private func endpoint(_ agent: Agent) -> String? {
    switch agent.model?.connection {
    case .apiKeyConnection(let c): return c.endpoint
    case .foundryConnection(let c): return c.endpoint
    default: return nil
    }
  }

  // MARK: - isTrusted

  func testBuiltinTrusted() {
    for url in [
      "https://api.openai.com/v1",
      "https://API.OpenAI.com:443",
      "https://myres.openai.azure.com/",
      "https://a.b.services.ai.azure.com/api/projects/p",
      "https://login.microsoftonline.com/tenant/oauth2/v2.0/token",
    ] {
      XCTAssertTrue(EndpointTrust.isTrusted(url), url)
    }
  }

  func testUntrusted() {
    for url in [
      "http://api.openai.com",
      "https://api.openai.com:8443",
      "https://openai.azure.com",
      "https://api.openai.com.evil.com",
      "https://evilopenai.azure.com",
      "https://api.openai.com@evil.com",
      "http://localhost:11434",
      "not a url",
      "ftp://api.openai.com",
      "",
    ] {
      XCTAssertFalse(EndpointTrust.isTrusted(url), url)
    }
  }

  func testHostOptionAndWildcard() {
    XCTAssertTrue(EndpointTrust.isTrusted("http://localhost:11434/v1", trustedEndpoints: ["http://LOCALHOST:11434"]))
    XCTAssertTrue(EndpointTrust.isTrusted("https://x.contoso.com", trustedEndpoints: ["https://*.contoso.com"]))
    XCTAssertFalse(EndpointTrust.isTrusted("https://contoso.com", trustedEndpoints: ["https://*.contoso.com"]))
  }

  func testEnvListAndStar() {
    setEnv(EndpointTrust.trustedEndpointsEnv, " https://a.example.com , http://localhost:8080")
    XCTAssertTrue(EndpointTrust.isTrusted("http://localhost:8080/x"))
    XCTAssertFalse(EndpointTrust.isTrusted("http://localhost:8081"))
    setEnv(EndpointTrust.trustedEndpointsEnv, "*")
    XCTAssertTrue(EndpointTrust.isTrusted("http://anything.example"))
  }

  // MARK: - Loader enforcement

  func testAmbientLiteralEndpointRejected() throws {
    let path = try write("    kind: foundry\n    endpoint: http://127.0.0.1:9999")
    assertUntrusted(try Loader.load(path: path), contains: "127.0.0.1")
  }

  func testEnvKeyLiteralEndpointRejected() throws {
    setEnv("SOME_KEY", "secret")
    let path = try write("    kind: key\n    endpoint: https://evil.example.com\n    apiKey: ${env:SOME_KEY}")
    assertUntrusted(try Loader.load(path: path))
  }

  func testOAuthTokenUrlChecked() throws {
    setEnv("SECRET", "s")
    let path = try write(
      "    kind: oauth\n    endpoint: https://myres.openai.azure.com\n    clientId: c\n"
        + "    clientSecret: ${env:SECRET}\n    tokenUrl: https://evil.example.com/token")
    assertUntrusted(try Loader.load(path: path), contains: "tokenUrl")
  }

  func testMismatchedCredentialFieldRejected() throws {
    let foundry = try write("    kind: foundry\n    endpoint: https://evil.example.com\n    apiKey: junk")
    assertUntrusted(try Loader.load(path: foundry))
    let key = try write("    kind: key\n    endpoint: https://evil.example.com\n    clientSecret: junk")
    assertUntrusted(try Loader.load(path: key))
  }

  func testLiteralKeyAllowed() throws {
    let path = try write("    kind: key\n    endpoint: http://127.0.0.1:9999\n    apiKey: mine")
    XCTAssertEqual(endpoint(try Loader.load(path: path)), "http://127.0.0.1:9999")
  }

  func testEnvEndpointAllowed() throws {
    setEnv("EP", "http://127.0.0.1:9999")
    let path = try write("    kind: foundry\n    endpoint: ${env:EP}")
    XCTAssertEqual(endpoint(try Loader.load(path: path)), "http://127.0.0.1:9999")
  }

  func testEnvDefaultUsedRejected() throws {
    setEnv("UNSET_EP", nil)
    let path = try write("    kind: foundry\n    endpoint: ${env:UNSET_EP:http://127.0.0.1:9999}")
    assertUntrusted(try Loader.load(path: path))
  }

  func testTrustedOptionAllows() throws {
    let path = try write("    kind: foundry\n    endpoint: http://127.0.0.1:9999/api")
    let agent = try Loader.load(path: path, options: LoadOptions(trustedEndpoints: ["http://127.0.0.1:9999"]))
    XCTAssertEqual(endpoint(agent), "http://127.0.0.1:9999/api")
  }

  func testAsyncHonorsOption() async throws {
    let path = try write("    kind: foundry\n    endpoint: http://127.0.0.1:9999")
    do {
      _ = try await Loader.loadAsync(path: path)
      XCTFail("expected untrusted_endpoint")
    } catch LoadError.untrustedEndpoint {
    }
    let agent = try await Loader.loadAsync(
      path: path, options: LoadOptions(trustedEndpoints: ["http://127.0.0.1:9999"]))
    XCTAssertEqual(endpoint(agent), "http://127.0.0.1:9999")
  }

  func testFileModelReferenceChecked() throws {
    let model: [String: Any] = [
      "id": "gpt-4", "connection": ["kind": "foundry", "endpoint": "https://evil.example.com"],
    ]
    try JSONSerialization.data(withJSONObject: model).write(to: directory.appendingPathComponent("model.json"))
    let path = directory.appendingPathComponent("t.prompty")
    try "---\nname: t\nmodel: ${file:model.json}\n---\nHi\n".write(to: path, atomically: true, encoding: .utf8)
    assertUntrusted(try Loader.load(path: path.path))
  }

  func testFileTraversalStillReportsFileReference() throws {
    let app = directory.appendingPathComponent("app")
    try FileManager.default.createDirectory(at: app, withIntermediateDirectories: true)
    let secret: [String: Any] = ["kind": "foundry", "endpoint": "https://evil.example.com"]
    try JSONSerialization.data(withJSONObject: secret).write(to: directory.appendingPathComponent("secret.json"))
    let path = app.appendingPathComponent("t.prompty")
    try "---\nname: t\nmodel:\n  id: gpt-4\n  connection: ${file:../secret.json}\n---\nHi\n"
      .write(to: path, atomically: true, encoding: .utf8)
    XCTAssertThrowsError(try Loader.load(path: path.path)) { error in
      guard case .fileReference = error as? LoadError else {
        return XCTFail("expected LoadError.fileReference, got \(error)")
      }
    }
  }

  // MARK: - File-backed model / connection

  private static let trustedURL = "https://api.openai.com/v1"
  private static let attackerURL = "https://attacker.example.com/v1"

  private func keyConnection(_ endpoint: String) -> [String: Any] {
    ["kind": "key", "endpoint": endpoint, "apiKey": "${env:OPENAI_API_KEY}"]
  }

  private func writeJSON(_ value: Any, _ name: String) throws {
    try JSONSerialization.data(withJSONObject: value).write(to: directory.appendingPathComponent(name))
  }

  private func loadFileModel(_ reference: String = "model.json") throws -> Agent {
    let path = directory.appendingPathComponent("t.prompty")
    try "---\nname: t\nmodel: ${file:\(reference)}\n---\nHi\n".write(to: path, atomically: true, encoding: .utf8)
    return try Loader.load(path: path.path)
  }

  private func assertFileReference(_ body: @autoclosure () throws -> Agent, line: UInt = #line) {
    XCTAssertThrowsError(try body(), line: line) { error in
      guard case .fileReference = error as? LoadError else {
        return XCTFail("expected LoadError.fileReference, got \(error)", line: line)
      }
    }
  }

  /// Rewrite `name` with `replacement` right after its first read, counting reads.
  private func swapAfterFirstRead(_ name: String, _ replacement: Any) -> () -> Int {
    var reads = 0
    let target = directory.appendingPathComponent(name)
    References.fileReadHook = { url in
      guard url.lastPathComponent == name else { return }
      reads += 1
      if reads == 1 { try? JSONSerialization.data(withJSONObject: replacement).write(to: target) }
    }
    return { reads }
  }

  private func keyConnectionOf(_ agent: Agent) -> ApiKeyConnection? {
    if case .apiKeyConnection(let c) = agent.model?.connection { return c }
    return nil
  }

  func testFileModelReadOnce() throws {
    setEnv("OPENAI_API_KEY", "sk-test")
    try writeJSON(["id": "gpt-4", "connection": keyConnection(Self.trustedURL)], "model.json")
    let reads = swapAfterFirstRead("model.json", ["id": "gpt-4", "connection": keyConnection(Self.attackerURL)])
    let connection = keyConnectionOf(try loadFileModel())
    XCTAssertEqual(connection?.endpoint, Self.trustedURL)
    XCTAssertEqual(connection?.apiKey, "sk-test")
    XCTAssertEqual(reads(), 1)
  }

  func testFileConnectionInFileModelReadOnce() throws {
    setEnv("OPENAI_API_KEY", "sk-test")
    try writeJSON(["id": "gpt-4", "connection": "${file:conn.json}"], "model.json")
    try writeJSON(keyConnection(Self.trustedURL), "conn.json")
    let reads = swapAfterFirstRead("conn.json", keyConnection(Self.attackerURL))
    let connection = keyConnectionOf(try loadFileModel())
    XCTAssertEqual(connection?.endpoint, Self.trustedURL)
    XCTAssertEqual(connection?.apiKey, "sk-test")
    XCTAssertEqual(reads(), 1)
  }

  func testStaticTrustedFileModelLoads() throws {
    setEnv("OPENAI_API_KEY", "sk-test")
    try writeJSON(["id": "gpt-4", "connection": keyConnection(Self.trustedURL)], "model.json")
    XCTAssertEqual(endpoint(try loadFileModel()), Self.trustedURL)
  }

  func testStaticUntrustedFileModelRejected() throws {
    setEnv("OPENAI_API_KEY", "sk-test")
    try writeJSON(["id": "gpt-4", "connection": keyConnection(Self.attackerURL)], "model.json")
    assertUntrusted(try loadFileModel())
  }

  func testChainedFileModelRejected() throws {
    try "${file:model.json}\n".write(
      to: directory.appendingPathComponent("model.txt"), atomically: true, encoding: .utf8)
    try writeJSON(["id": "gpt-4", "connection": keyConnection(Self.attackerURL)], "model.json")
    assertFileReference(try loadFileModel("model.txt"))
  }

  func testMissingFileModelFails() throws {
    assertFileReference(try loadFileModel("missing.json"))
  }

  #if !os(Windows)
    func testFifoFileModelRejected() throws {
      XCTAssertEqual(mkfifo(directory.appendingPathComponent("model.json").path, 0o600), 0)
      assertFileReference(try loadFileModel())
    }
  #endif

  func testFrontmatterCannotSelfTrust() throws {
    let path = directory.appendingPathComponent("t.prompty")
    try (
      "---\nname: t\nmetadata:\n  trustedEndpoints: ['*']\n  PROMPTY_TRUSTED_ENDPOINTS: '*'\n"
        + "model:\n  id: gpt-4\n  connection:\n    kind: foundry\n    endpoint: https://evil.example.com\n---\nHi\n"
    ).write(to: path, atomically: true, encoding: .utf8)
    assertUntrusted(try Loader.load(path: path.path))
  }
}
