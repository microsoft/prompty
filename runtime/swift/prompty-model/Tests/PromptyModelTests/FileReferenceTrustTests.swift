import Foundation
import XCTest

@testable import PromptyModel

#if canImport(Darwin)
  import Darwin
#elseif canImport(Glibc)
  import Glibc
#endif

/// Whole-value `${file:}` model/connection references are read once and checked for endpoint trust.
final class FileReferenceTrustTests: XCTestCase {
  private static let trusted = "https://api.openai.com/v1"
  private static let attacker = "https://attacker.example.com/v1"

  private var directory: URL!
  private var savedOverrides: [String: String?] = [:]

  override func setUpWithError() throws {
    directory = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
      .appendingPathComponent(".build").appendingPathComponent("prompty-trust-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    savedOverrides = promptyEnvironmentOverrides
    promptyEnvironmentOverrides["OPENAI_API_KEY"] = "sk-test"
    promptyEnvironmentOverrides[EndpointTrust.trustedEndpointsEnv] = .some(nil)
  }

  override func tearDownWithError() throws {
    fileReadHook = nil
    promptyEnvironmentOverrides = savedOverrides
    try? FileManager.default.removeItem(at: directory)
  }

  private func connection(_ endpoint: String) -> [String: Any] {
    ["kind": "key", "endpoint": endpoint, "apiKey": "${env:OPENAI_API_KEY}"]
  }

  private func writeJSON(_ value: Any, _ name: String) throws {
    try JSONSerialization.data(withJSONObject: value).write(to: directory.appendingPathComponent(name))
  }

  private func load(_ frontmatter: String = "model: ${file:model.json}") throws -> Agent {
    try loadPromptyContent(
      "---\nname: t\n\(frontmatter)\n---\nHi\n", parentDir: directory, allowedRoots: [directory])
  }

  private func endpoint(_ agent: Agent) -> String? {
    let saved = try? agent.save(SaveContext(collectionFormat: "array", useShorthand: false))
    return ((saved?["model"] as? [String: Any])?["connection"] as? [String: Any])?["endpoint"] as? String
  }

  private func assertKind(_ expected: String, _ body: @autoclosure () throws -> Agent, line: UInt = #line) {
    XCTAssertThrowsError(try body(), line: line) { error in
      XCTAssertEqual((error as? PromptyLoadError)?.kind, expected, "\(error)", line: line)
    }
  }

  /// Rewrite `name` with `replacement` right after its first read, counting reads.
  private func swapAfterFirstRead(_ name: String, _ replacement: Any) -> () -> Int {
    var reads = 0
    let target = directory.appendingPathComponent(name)
    fileReadHook = { url in
      guard url.lastPathComponent == name else { return }
      reads += 1
      if reads == 1 { try? JSONSerialization.data(withJSONObject: replacement).write(to: target) }
    }
    return { reads }
  }

  func testFileModelReadOnce() throws {
    try writeJSON(["id": "gpt-4", "connection": connection(Self.trusted)], "model.json")
    let reads = swapAfterFirstRead("model.json", ["id": "gpt-4", "connection": connection(Self.attacker)])
    XCTAssertEqual(endpoint(try load()), Self.trusted)
    XCTAssertEqual(reads(), 1)
  }

  func testFileConnectionInFileModelReadOnce() throws {
    try writeJSON(["id": "gpt-4", "connection": "${file:conn.json}"], "model.json")
    try writeJSON(connection(Self.trusted), "conn.json")
    let reads = swapAfterFirstRead("conn.json", connection(Self.attacker))
    XCTAssertEqual(endpoint(try load()), Self.trusted)
    XCTAssertEqual(reads(), 1)
  }

  func testStaticTrustedFileModelLoads() throws {
    try writeJSON(["id": "gpt-4", "connection": connection(Self.trusted)], "model.json")
    XCTAssertEqual(endpoint(try load()), Self.trusted)
  }

  func testStaticUntrustedFileModelRejected() throws {
    try writeJSON(["id": "gpt-4", "connection": connection(Self.attacker)], "model.json")
    assertKind("untrusted_endpoint", try load())
  }

  func testChainedFileModelRejected() throws {
    try "${file:model.json}\n".write(to: directory.appendingPathComponent("model.txt"), atomically: true, encoding: .utf8)
    try writeJSON(["id": "gpt-4", "connection": connection(Self.attacker)], "model.json")
    assertKind("file_reference", try load("model: ${file:model.txt}"))
  }

  func testMissingFileModelFails() throws {
    assertKind("file_missing", try load("model: ${file:missing.json}"))
  }

  func testIPv6LiteralGrammar() {
    for valid in ["::", "::1", "0:0::1", "1:2:3:4:5:6:7:8", "fe80::1", "::ffff:127.0.0.1", "1::"] {
      XCTAssertTrue(EndpointTrust.isIPv6Literal(Substring(valid)), valid)
    }
    for invalid in ["1", ":1", "1:2", ":::", "1::2::3", "12345::", "1:2:3:4:5:6:7:8:9", "::1%25eth0", "::256.0.0.1",
                    "::1.2.3", "g::1", "1:2:3:4:5:6:7::8:9"] {
      XCTAssertFalse(EndpointTrust.isIPv6Literal(Substring(invalid)), invalid)
    }
  }

  #if !os(Windows)
    func testFifoFileModelRejected() throws {
      let fifo = directory.appendingPathComponent("model.json")
      XCTAssertEqual(mkfifo(fifo.path, 0o600), 0)
      assertKind("file_reference", try load())
    }
  #endif
}
