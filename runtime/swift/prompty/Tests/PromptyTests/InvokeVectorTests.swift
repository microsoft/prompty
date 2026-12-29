import Foundation
import PromptyModel
import XCTest

@testable import Prompty
@testable import PromptyOpenAI

#if canImport(FoundationNetworking)
  import FoundationNetworking
#endif

/// Conformance against the `PromptConformance.invoke` cases in `vectors.json`.
///
/// This is the authoritative Swift runner for the invoke seam: the
/// `prompty-model` reference harness waives it because that package has no
/// pipeline or providers. Each vector runs the real top-level
/// ``Pipeline/invoke(_:inputs:registry:)`` (prepare, the real
/// ``OpenAIExecutor`` and ``OpenAIProcessor``). Only the network is replaced:
/// a `URLProtocol` stub records the bytes actually sent and answers with the
/// vector's canned provider response.

final class InvokeVectorTests: XCTestCase {

  /// Records each request and replies with ``reply``.
  final class StubProtocol: URLProtocol {
    nonisolated(unsafe) static var reply = Data()
    nonisolated(unsafe) static var captured: [(method: String, path: String, body: Data)] = []

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
      Self.captured.append(
        (request.httpMethod ?? "", request.url?.path ?? "", Self.body(of: request)))
      let response = HTTPURLResponse(
        url: request.url!, statusCode: 200, httpVersion: "HTTP/1.1",
        headerFields: ["Content-Type": "application/json"])!
      client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
      client?.urlProtocol(self, didLoad: Self.reply)
      client?.urlProtocolDidFinishLoading(self)
    }

    override func stopLoading() {}

    /// URLSession moves `httpBody` into `httpBodyStream` before a protocol sees it.
    private static func body(of request: URLRequest) -> Data {
      if let body = request.httpBody { return body }
      guard let stream = request.httpBodyStream else { return Data() }
      stream.open()
      defer { stream.close() }
      var data = Data()
      var buffer = [UInt8](repeating: 0, count: 4096)
      while stream.hasBytesAvailable {
        let read = stream.read(&buffer, maxLength: buffer.count)
        if read <= 0 { break }
        data.append(buffer, count: read)
      }
      return data
    }
  }

  func testInvokeVectors() async throws {
    var run = VectorRun(stage: "invoke")
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubProtocol.self]
    let session = URLSession(configuration: configuration)

    for vector in try Spec.vectors("invoke") {
      let name = vector["name"] as? String ?? "<unnamed>"
      let input = vector["input"] as? [String: Any] ?? [:]
      let expected = vector["expected"] as? [String: Any] ?? [:]

      await run.checkAsync(name) {
        StubProtocol.captured = []
        StubProtocol.reply = try JSONSerialization.data(withJSONObject: input["response"] ?? [:])

        var data = input["agent"] as? [String: Any] ?? [:]
        data["kind"] = "prompt"
        var model = data["model"] as? [String: Any] ?? [:]
        var connection = model["connection"] as? [String: Any] ?? [:]
        connection["endpoint"] = "http://stub.local/v1"
        model["connection"] = connection
        data["model"] = model
        let agent = try Agent.load(data)

        let registry = Registry()
        registry.registerDefaults()
        registry.register(executor: OpenAIExecutor(session: session), for: "openai")
        registry.register(processor: OpenAIProcessor(), for: "openai")

        let result = try await Pipeline.invoke(
          agent, inputs: input["inputs"] as? [String: Any] ?? [:], registry: registry)

        try expect(
          StubProtocol.captured.count == 1,
          "expected exactly one provider request, got \(StubProtocol.captured.count)")
        let request = StubProtocol.captured[0]
        try expect(
          request.method == "POST" && request.path == "/v1/embeddings",
          "unexpected request \(request.method) \(request.path)")
        let body = try JSONSerialization.jsonObject(with: request.body)
        try expectEqual(body, expected["request"], "request")

        // Round-trip through JSON so the observed result is the serialized shape.
        let encoded = try JSONSerialization.data(
          withJSONObject: result ?? NSNull(), options: [.fragmentsAllowed])
        let observed = try JSONSerialization.jsonObject(with: encoded, options: [.fragmentsAllowed])
        try expectEqual(observed, expected["result"], "result")
      }
    }

    run.assertClean()
  }
}
