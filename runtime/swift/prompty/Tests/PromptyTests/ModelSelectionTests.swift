import Foundation

import PromptyModel

import XCTest

@testable import Prompty
@testable import PromptyOpenAI

/// Model selection on the executor path (spec §7.0).
final class ModelSelectionTests: XCTestCase {

  private final class Captured: @unchecked Sendable {
    private let lock = NSLock()
    private var codes: [String] = []
    func append(_ code: String) {
      lock.lock()
      defer { lock.unlock() }
      codes.append(code)
    }
    var all: [String] {
      lock.lock()
      defer { lock.unlock() }
      return codes
    }
  }

  private func agent(apiType: String, id: String? = nil) throws -> Agent {
    var model: [String: Any] = [
      "provider": "openai",
      "apiType": apiType,
      "connection": ["kind": "key", "endpoint": "https://example.invalid/v1", "apiKey": "sk-test"],
    ]
    if let id { model["id"] = id }
    return try Agent.load(["kind": "prompt", "name": "model-selection", "model": model])
  }

  // Mirrors the first step of every executor: select the model, then emit any warning.
  private func execute(_ agent: Agent) async -> [String] {
    let captured = Captured()
    let previous = ModelSelectionWarnings.handler
    ModelSelectionWarnings.handler = { code, _ in captured.append(code) }
    defer { ModelSelectionWarnings.handler = previous }
    if let selection = try? agent.selectModel() { ModelSelectionWarnings.emit(selection) }
    return captured.all
  }

  func testEmbeddingWithoutIdEmitsDeprecationWarning() async throws {
    let codes = await execute(try agent(apiType: "embedding"))
    XCTAssertEqual(codes, [modelIdMissingEmbeddingDefaultWarning])
  }

  func testExplicitEmbeddingIdDoesNotWarn() async throws {
    let codes = await execute(try agent(apiType: "embedding", id: "text-embedding-3-small"))
    XCTAssertEqual(codes, [])
  }

  func testMissingChatIdThrowsModelIdRequired() async throws {
    do {
      _ = try await OpenAIExecutor().execute(agent: try agent(apiType: "chat", id: "  "), messages: [])
      XCTFail("expected ModelIdRequiredError")
    } catch let error as ModelIdRequiredError {
      XCTAssertEqual(error, ModelIdRequiredError(provider: "openai", apiType: "chat"))
      XCTAssertEqual(
        error.message,
        "model.id is required for provider 'openai' apiType 'chat'. Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name).")
    }
  }
}
