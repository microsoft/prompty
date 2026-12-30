import Foundation
import PromptyModel
import XCTest

@testable import Prompty
@testable import PromptyAnthropic

/// Conformance against the `WireConformance.toolRoundTrip` cases in `vectors.json`.
///
/// The `prompty-model` reference harness waives this seam because that package
/// has no Anthropic tool formatter. Each vector feeds the real
/// ``AnthropicWire/toolMessages(rawResponse:calls:results:)`` output straight
/// into ``AnthropicWire/chatArgs(_:messages:)`` and grades the request's
/// `messages`, so the handoff between the two (spec §9.4/§9.5) is what is tested.
final class ToolRoundTripVectorTests: XCTestCase {

  func testToolRoundTripVectors() throws {
    var run = VectorRun(stage: "tool_round_trip")

    for vector in try Spec.vectors("tool_round_trip") {
      let name = vector["name"] as? String ?? "<unnamed>"
      let input = vector["input"] as? [String: Any] ?? [:]
      let expected = vector["expected"] as? [String: Any] ?? [:]

      run.check(name) {
        var data = input["agent"] as? [String: Any] ?? [:]
        data["kind"] = "prompt"
        data["name"] = "tool_round_trip"
        let agent = try Agent.load(data)

        let calls = (input["tool_calls"] as? [[String: Any]] ?? []).map { raw in
          ToolCall(
            id: raw["id"] as? String ?? "",
            name: raw["name"] as? String ?? "",
            arguments: raw["arguments"] as? String ?? "")
        }
        let results = (input["tool_results"] as? [Any] ?? []).map { "\($0)" }

        let messages = AnthropicWire.toolMessages(
          rawResponse: input["raw_response"] ?? [:], calls: calls, results: results)
        let body = try AnthropicWire.chatArgs(agent, messages: messages)
        try expectEqual(body["messages"], expected["messages"], "messages")
      }
    }

    run.assertClean()
  }
}
