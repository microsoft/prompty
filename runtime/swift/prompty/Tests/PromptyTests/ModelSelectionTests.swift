import Foundation

import PromptyModel

import XCTest

@testable import Prompty
@testable import PromptyOpenAI

/// Model selection on the executor path (spec §7.0).
final class ModelSelectionTests: XCTestCase {

  private func agent(apiType: String, id: String? = nil) throws -> Agent {
    var model: [String: Any] = [
      "provider": "openai",
      "apiType": apiType,
      "connection": ["kind": "key", "endpoint": "https://example.invalid/v1", "apiKey": "sk-test"],
    ]
    if let id { model["id"] = id }
    return try Agent.load(["kind": "prompt", "name": "model-selection", "model": model])
  }

  func testMissingEmbeddingIdThrowsModelIdRequired() async throws {
    do {
      _ = try await OpenAIExecutor().execute(agent: try agent(apiType: "embedding"), messages: [])
      XCTFail("expected ModelIdRequiredError")
    } catch let error as ModelIdRequiredError {
      XCTAssertEqual(error, ModelIdRequiredError(provider: "openai", apiType: "embedding"))
    }
  }

  func testExplicitEmbeddingIdIsSelectedVerbatim() throws {
    XCTAssertEqual(try agent(apiType: "embedding", id: " text-embedding-3-small ").selectModel(), " text-embedding-3-small ")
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
