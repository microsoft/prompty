import Foundation
#if canImport(FoundationNetworking)
  import FoundationNetworking
#endif

@testable import PromptyModel

enum VectorAdapters {
  static func adapters() -> [String: VectorAdapter] {
    [
      "DiscoveryConformance.enrich": VectorAdapter { input, context in
        let provider = context.provider ?? ""
        guard let input else {
          throw VectorError("Missing input")
        }
        let base = try ModelInfo.load(input)
        return try Discovery.enrich(base, provider: provider).save()
      },
      "DiscoveryConformance.mapModel": VectorAdapter { input, context in
        let provider = context.provider ?? ""
        return try Discovery.mapModel(input, provider: provider).save()
      },
      "WireConformance.toRequest": VectorAdapter(
        sync: { input, _ in try wireInvoke(input) },
        normalize: { observed, context in projectNormalize(observed, context) }
      ),
      "LoadConformance.load": VectorAdapter(
        sync: { input, context in try loadInvoke(input, context) },
        normalize: { observed, context in projectNormalize(observed, context) }
      ),
      "TurnConformance.replay": VectorAdapter(
        sync: { input, context in replayInvoke(input, context) }
      ),
      "TurnConformance.run": VectorAdapter(
        asynchronous: { input, context in runInvoke(input, context) },
        normalize: { observed, context in runNormalize(observed, context) }
      ),
      "TurnConformance.runTurn": VectorAdapter(
        asynchronous: { input, context in try runTurnInvoke(input, context) },
        normalize: { observed, context in projectNormalize(observed, context) }
      ),
      "MemoryConformance.operate": VectorAdapter(
        sync: { input, context in try memoryOperate(input, context) },
        normalize: { observed, context in projectNormalize(observed, context) }
      ),
      "PromptConformance.render": VectorAdapter(
        sync: { input, _ in try promptRenderInvoke(input) }
      ),
      "LiveProviderConformance.invoke": VectorAdapter(
        asynchronous: { input, context in try await liveProviderInvoke(input, context) },
        normalize: { observed, context in projectNormalize(observed, context) }
      ),
    ]
  }

  static func waivers() -> [String: String] {
    // The model package has no strict prepare pipeline or resilient
    // tool-argument parser yet (#639).
    let gap = "model package lacks strict prepare and resilient tool-argument parsing (#639)"
    return [
      "PromptConformance.prepare": gap,
      "PromptConformance.parseToolArguments": gap,
      // The model package has no pipeline or providers; swift/prompty's
      // InvokeVectorTests runs these vectors through Pipeline.invoke.
      "PromptConformance.invoke":
        "model package has no invoke pipeline; covered by swift/prompty InvokeVectorTests",
      "WireConformance.toolRoundTrip":
        "model package has no Anthropic tool formatter; covered by swift/prompty ToolRoundTripVectorTests",
    ]
  }

  static func promptRenderInvoke(_ input: Any?) throws -> Any? {
    let object = input as? [String: Any] ?? [:]
    var data: [String: Any] = ["kind": "prompt"]
    for (key, value) in object["agent"] as? [String: Any] ?? [:] {
      data[key] = value
    }
    data["instructions"] = object["template"]
    let agent = try Agent.load(data)
    let (rendered, _) = try render(agent: agent, inputs: object["inputs"] as? [String: Any] ?? [:])
    return ["rendered": rendered]
  }

  static func capabilities() -> [String: (VectorContext) -> Bool] {
    [
      "provider:openai": { _ in envPresent("OPENAI_API_KEY") },
      "provider:anthropic": { _ in envPresent("ANTHROPIC_API_KEY") },
      "provider:foundry-key": { _ in
        envPresent("AZURE_OPENAI_ENDPOINT", "AZURE_OPENAI_API_KEY", "AZURE_OPENAI_CHAT_DEPLOYMENT")
      },
      "provider:foundry-entra": { _ in false },
    ]
  }

  static func doubles() -> Any? {
    [:] as [String: Any]
  }

  static func envPresent(_ names: String...) -> Bool {
    names.allSatisfy { !(ProcessInfo.processInfo.environment[$0] ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
  }

  static func liveProviderInvoke(_ input: Any?, _ context: VectorContext) async throws -> Any? {
    guard let flags = input as? [String: Any] else {
      throw VectorError("Missing live provider input")
    }
    let provider = (flags["provider"] as? String ?? "openai").lowercased()
    let apiType = flags["apiType"] as? String ?? "chat"
    let model = flags["model"] as? String ?? ""
    let messages = liveWireMessages(flags["messages"] as? [[String: Any]] ?? [])
    let wire = try buildWireRequest([
      "provider": provider,
      "apiType": apiType,
      "model_id": model,
      "messages": messages,
      "options": flags["options"] as? [String: Any] ?? [:],
    ])

    let response = try await liveHttp(provider: provider, model: model, endpoint: flags["endpoint"] as? String, body: wire)
    let processed = processResponse(provider: provider, apiType: apiType, response: response, hasOutputs: false)
    let content = processed as? String
    return [
      "accepted": true,
      "contentNonEmpty": content.map { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty } ?? !(processed is NSNull),
    ]
  }

  static func liveWireMessages(_ messages: [[String: Any]]) -> [[String: Any]] {
    messages.map { message in
      [
        "role": message["role"] as? String ?? "user",
        "content": [
          [
            "kind": "text",
            "value": message["content"] as? String ?? "",
          ]
        ],
      ]
    }
  }

  static func liveHttp(provider: String, model: String, endpoint: String?, body: [String: Any]) async throws -> Any {
    let url: URL
    var requestBody = body
    switch provider {
    case "anthropic":
      guard let urlValue = URL(string: "https://api.anthropic.com/v1/messages") else {
        throw VectorError("Invalid Anthropic endpoint")
      }
      url = urlValue
    case "foundry", "azure":
      let base = endpoint?.trimmingCharacters(in: CharacterSet(charactersIn: "/")) ?? ""
      guard !base.isEmpty,
        let urlValue = URL(string: "\(base)/openai/deployments/\(model)/chat/completions?api-version=2024-12-01-preview")
      else {
        throw VectorError("Invalid Foundry endpoint")
      }
      requestBody.removeValue(forKey: "model")
      url = urlValue
    default:
      guard let urlValue = URL(string: "https://api.openai.com/v1/chat/completions") else {
        throw VectorError("Invalid OpenAI endpoint")
      }
      url = urlValue
    }

    var request = URLRequest(url: url)
    request.httpMethod = "POST"
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    switch provider {
    case "anthropic":
      request.setValue(ProcessInfo.processInfo.environment["ANTHROPIC_API_KEY"], forHTTPHeaderField: "x-api-key")
      request.setValue("2023-06-01", forHTTPHeaderField: "anthropic-version")
    case "foundry", "azure":
      request.setValue(ProcessInfo.processInfo.environment["AZURE_OPENAI_API_KEY"], forHTTPHeaderField: "api-key")
    default:
      request.setValue("Bearer \(ProcessInfo.processInfo.environment["OPENAI_API_KEY"] ?? "")", forHTTPHeaderField: "Authorization")
    }
    request.httpBody = try JSONSerialization.data(withJSONObject: requestBody, options: [])

    let (data, response) = try await URLSession.shared.data(for: request)
    guard let http = response as? HTTPURLResponse else {
      throw VectorError("Live provider returned a non-HTTP response")
    }
    guard (200..<300).contains(http.statusCode) else {
      let text = String(data: data, encoding: .utf8) ?? ""
      throw VectorError("Live provider rejected request with HTTP \(http.statusCode)", payload: text)
    }
    return try JSONSerialization.jsonObject(with: data)
  }

  // MARK: - Projection helpers

  /// Project ``observed`` onto the shape of ``expected`` (subset semantics),
  /// mirroring the Python reference ``_project``. Only keys/indices present in
  /// ``expected`` are retained so partial vectors compare cleanly; wrong values
  /// still fail and list-length mismatches are preserved.
  static func project(_ observed: Any?, _ expected: Any?) -> Any? {
    if let expectedDict = expected as? [String: Any], let observedDict = observed as? [String: Any]
    {
      var out: [String: Any] = [:]
      for key in expectedDict.keys {
        out[key] = project(observedDict[key], expectedDict[key]) ?? NSNull()
      }
      return out
    }
    if let expectedArr = expected as? [Any], let observedArr = observed as? [Any] {
      if observedArr.count != expectedArr.count { return observedArr }
      return zip(observedArr, expectedArr).map { project($0, $1) ?? NSNull() }
    }
    return normalizeScalar(observed)
  }

  static func normalizeScalar(_ value: Any?) -> Any? {
    if let number = value as? NSNumber {
      if TypraRuntime.isBoolNumber(number) { return number.boolValue }
      let double = number.doubleValue
      let rounded = double.rounded()
      if abs(double - rounded) < 0.000_001 { return Int(rounded) }
      return (double * 1_000_000).rounded() / 1_000_000
    }
    if let value = value as? Float {
      let double = Double(value)
      let rounded = double.rounded()
      if abs(double - rounded) < 0.000_001 { return Int(rounded) }
      return (double * 1_000_000).rounded() / 1_000_000
    }
    if let value = value as? Double {
      let rounded = value.rounded()
      if abs(value - rounded) < 0.000_001 { return Int(rounded) }
      return (value * 1_000_000).rounded() / 1_000_000
    }
    return value
  }

  static func projectNormalize(_ observed: Any?, _ context: VectorContext) -> Any? {
    project(observed, context.vector["expected"] ?? context.vector["expectedError"])
  }

  static func memoryOperate(_ input: Any?, _ context: VectorContext) throws -> Any? {
    guard let flags = input as? [String: Any] else {
      throw VectorError("Missing memory input")
    }
    let operation = flags["operation"] as? String ?? ""
    var store = try MemoryStore.load(flags["store"] ?? ["entries": []])

    switch operation {
    case "recall":
      return [
        "results": recall(store, query: flags["query"] as? String ?? "", limit: intValue(flags["limit"]))
          .map(memoryResult)
      ]
    case "remember":
      remember(
        &store,
        try MemoryEntry.load(flags["entry"] ?? [:]),
        maxEntries: intValue(flags["max_entries"])
      )
      return ["store": try store.save()]
    case "clear":
      let category = try (flags["category"] as? String).map { try MemoryCategory.parse($0) }
      let removed = clearMemory(&store, category: category)
      return ["removed": removed, "store": try store.save()]
    case "update":
      do {
        try updateMemory(
          &store,
          index: intValue(flags["index"]),
          entry: try MemoryEntry.load(flags["entry"] ?? [:])
        )
      } catch MemoryError.indexOutOfRange(let message) {
        throw VectorError(message, payload: ["kind": "index_out_of_range"])
      }
      return ["store": try store.save()]
    case "format":
      let results = recall(store, query: flags["query"] as? String ?? "", limit: intValue(flags["limit"]))
      return [
        "system_prompt": formatForSystemPrompt(store),
        "recall_results": formatRecallResults(results),
      ]
    case "snapshot":
      remember(
        &store,
        try MemoryEntry.load(flags["entry"] ?? [:]),
        maxEntries: intValue(flags["max_entries"])
      )
      let reloaded = try MemoryStore.load(try store.save())
      let recalled = recall(reloaded, query: flags["query"] as? String ?? "", limit: intValue(flags["limit"]))
        .map { $0.entry.content }
      return ["store": try reloaded.save(), "recalled": recalled]
    default:
      throw VectorError("Unsupported memory operation: \(operation)")
    }
  }

  static func memoryResult(_ result: ScoredMemory) -> [String: Any] {
    let rounded = result.score.rounded()
    let score: Any = abs(result.score - rounded) < 0.000_001 ? Int(rounded) : result.score
    return [
      "content": result.entry.content,
      "category": result.entry.category.rawValue,
      "score": score,
      "keyword_matches": result.keywordMatches,
    ]
  }

  static func intValue(_ value: Any?) -> Int {
    if let value = value as? Int { return value }
    if let value = value as? Double { return Int(value) }
    if let value = value as? NSNumber { return value.intValue }
    return 0
  }

  static func seamDiscriminator(_ input: [String: Any], _ path: String...) throws -> String {
    var node: Any? = input["agent"]
    for key in path {
      guard let object = node as? [String: Any] else {
        node = nil
        break
      }
      node = object[key]
    }
    if let value = node as? String, !value.isEmpty {
      return value
    }
    let dotted = (["agent"] + path).joined(separator: ".")
    throw VectorError(
      "vector input missing @dispatch discriminator at '\(dotted)'; every conformance vector must nest the discriminator under the seam-param path (no flat-sibling fallback).")
  }

  // MARK: - WireConformance.toRequest

  static func wireInvoke(_ input: Any?) throws -> Any? {
    var object = input as? [String: Any] ?? [:]
    object["provider"] = try seamDiscriminator(object, "model", "provider")
    do {
      return ["request_body": try buildWireRequest(object)]
    } catch let error as ModelIdRequiredError {
      throw VectorError(error.message, payload: error.payload)
    }
  }

  // MARK: - LoadConformance.load

  static func loadInvoke(_ input: Any?, _ context: VectorContext) throws -> Any? {
    let object = input as? [String: Any] ?? [:]
    let env = object["env"] as? [String: Any] ?? [:]
    let restore = applyEnv(env, unset: env[EndpointTrust.trustedEndpointsEnv] == nil ? [EndpointTrust.trustedEndpointsEnv] : [])
    defer { restore() }
    let trusted = (object["trustedEndpoints"] as? [Any] ?? []).compactMap { $0 as? String }

    // Input-validation vectors carry inputs alongside frontmatter at the top level;
    // full-load vectors nest inputs inside the frontmatter.
    if object["inputs"] != nil, object["frontmatter"] != nil {
      do {
        let agent = try buildAgentFromData(unwrapProperties(object["frontmatter"] as? [String: Any] ?? [:]))
        return ["validated_inputs": try validateInputs(agent: agent, provided: object["inputs"] as? [String: Any] ?? [:])]
      } catch {
        throw VectorError(String(describing: error), payload: canonicalLoadPayload(error))
      }
    }

    do {
      let agent: Agent
      if let fixture = object["fixture"] as? String, !fixture.isEmpty {
        agent = try loadPromptyFile(findSpecFixtures(context.baseDir).appendingPathComponent(fixture), trustedEndpoints: trusted)
      } else if let raw = object["frontmatter_raw"] as? String, !raw.isEmpty {
        agent = try loadFromRaw(raw, trustedEndpoints: trusted)
      } else if object["frontmatter"] is [String: Any] {
        agent = try materializeAndLoad(object, trustedEndpoints: trusted)
      } else {
        return ["error": "<no loadable input>"]
      }
      return try canonicalAgent(agent)
    } catch {
      throw VectorError(String(describing: error), payload: canonicalLoadPayload(error))
    }
  }

  static func unwrapProperties(_ data: [String: Any]) -> [String: Any] {
    var data = data
    for field in ["inputs", "outputs"] {
      if let object = data[field] as? [String: Any], let properties = object["properties"] {
        data[field] = properties
      }
    }
    return data
  }

  static func scratchDir(_ prefix: String) throws -> URL {
    let root = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
      .appendingPathComponent(".build").appendingPathComponent(prefix + UUID().uuidString)
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    return root
  }

  static func loadFromRaw(_ raw: String, trustedEndpoints: [String] = []) throws -> Agent {
    let dir = try scratchDir("prompty-load-")
    defer { try? FileManager.default.removeItem(at: dir) }
    return try loadPromptyContent(
      raw.replacingOccurrences(of: "\r\n", with: "\n"), parentDir: dir, allowedRoots: [dir],
      trustedEndpoints: trustedEndpoints)
  }

  static func materializeAndLoad(_ input: [String: Any], trustedEndpoints: [String] = []) throws -> Agent {
    let tempBase = try scratchDir("prompty-load-")
    defer { try? FileManager.default.removeItem(at: tempBase) }
    var agentDir = tempBase
    if let subdir = input["agent_subdir"] as? String, !subdir.isEmpty {
      agentDir = tempBase.appendingPathComponent(subdir)
    }
    try FileManager.default.createDirectory(at: agentDir, withIntermediateDirectories: true)
    for (name, content) in input["files"] as? [String: Any] ?? [:] {
      let path = relativeFileURL(name, base: agentDir)
      try FileManager.default.createDirectory(at: path.deletingLastPathComponent(), withIntermediateDirectories: true)
      try fileContentData(content).write(to: path)
    }
    var frontmatter = input["frontmatter"] as? [String: Any] ?? [:]
    let root = agentDir.standardizedFileURL
    try checkEndpointTrust(&frontmatter, parentDir: agentDir, allowedRoots: [root], trustedEndpoints: trustedEndpoints)
    try resolveReferences(&frontmatter, parentDir: agentDir, allowedRoots: [root])
    return try buildAgentFromData(frontmatter)
  }

  static func fileContentData(_ content: Any) throws -> Data {
    if let string = content as? String { return Data(string.utf8) }
    return try JSONSerialization.data(withJSONObject: content)
  }

  static func findSpecFixtures(_ baseDir: URL) -> URL {
    var dir = baseDir
    for _ in 0..<12 {
      let candidate = dir.appendingPathComponent("spec").appendingPathComponent("fixtures")
      var isDir: ObjCBool = false
      if FileManager.default.fileExists(atPath: candidate.path, isDirectory: &isDir), isDir.boolValue {
        return candidate
      }
      let parent = dir.deletingLastPathComponent()
      if parent.path == dir.path { break }
      dir = parent
    }
    return baseDir.appendingPathComponent("spec").appendingPathComponent("fixtures")
  }

  static func canonicalAgent(_ agent: Agent) throws -> [String: Any] {
    let context = SaveContext(collectionFormat: "array", useShorthand: false)
    var out = try agent.save(context)
    out["kind"] = "prompt"
    if let instructions = out["instructions"] as? String {
      out["instructions"] = instructions.trimmingCharacters(in: CharacterSet(charactersIn: "\n"))
    }
    if var tools = out["tools"] as? [[String: Any]] {
      for index in tools.indices {
        if let bindings = tools[index]["bindings"] as? [[String: Any]] {
          tools[index]["bindings"] = bindingsToMap(bindings)
        }
      }
      out["tools"] = tools
    }
    return out
  }

  static func bindingsToMap(_ bindings: [[String: Any]]) -> [String: Any] {
    var out: [String: Any] = [:]
    for binding in bindings {
      guard let name = binding["name"] as? String, !name.isEmpty else { continue }
      var rest = binding
      rest.removeValue(forKey: "name")
      out[name] = rest
    }
    return out
  }

  // Map a typed `PromptyLoadError` onto its canonical `{kind, [field]}` payload by the error's
  // TYPE and taxonomy variant -- never by matching message text. Returns nil for an untyped error
  // so the harness compares its message instead and an unexpected failure surfaces plainly.
  static func canonicalLoadPayload(_ error: Error) -> Any? {
    guard let load = error as? PromptyLoadError else { return nil }
    let kind: String
    switch load.kind {
    case "env": kind = "env_var_not_set"
    case "file_traversal", "file_missing": kind = "file_reference"
    case "not_found": kind = "file_not_found"
    case "frontmatter": kind = "invalid_frontmatter"
    case "template": kind = "invalid_template"
    case "required_input": kind = "missing_required_input"
    default: kind = load.kind
    }
    var payload: [String: Any] = ["kind": kind]
    if let field = load.field { payload["field"] = field }
    return payload
  }

  /// Apply a vector's `env` (and force-unset `unset`) through `promptyEnvironmentOverrides`,
  /// returning a closure that restores the prior override state exactly.
  static func applyEnv(_ value: Any?, unset: [String] = []) -> () -> Void {
    let env = value as? [String: Any] ?? [:]
    var saved: [String: String??] = [:]
    func save(_ key: String) {
      if !saved.keys.contains(key) {
        saved[key] = promptyEnvironmentOverrides.keys.contains(key) ? .some(promptyEnvironmentOverrides[key] ?? nil) : .none
      }
    }
    for (key, raw) in env {
      save(key)
      promptyEnvironmentOverrides[key] = "\(raw)"
    }
    for key in unset {
      save(key)
      promptyEnvironmentOverrides[key] = .some(nil)
    }
    return {
      for (key, previous) in saved {
        if let previous {
          promptyEnvironmentOverrides[key] = previous
        } else {
          promptyEnvironmentOverrides.removeValue(forKey: key)
        }
      }
    }
  }

  // MARK: - TurnConformance.replay

  static func replayInvoke(_ input: Any?, _ context: VectorContext) -> Any? {
    let resolved = input as? [String: Any] ?? [:]
    let name = context.vector["name"] as? String ?? ""
    let sessionId = resolved["sessionId"] as? String ?? ""
    let turnId = resolved["turnId"] as? String ?? ""
    let inputs = resolved["inputs"] as? [String: Any] ?? [:]
    let maxIterations = (resolved["maxIterations"] as? NSNumber)?.intValue

    // Scenario script: pick the scripted model responses, tool set, and
    // permission mode by scenario name — exactly as the C#/Java reference
    // replay adapters do. The event trace itself is produced by the real
    // ``SessionReplayRunner`` engine, never hand-written here.
    let invokeModel:
      (Int, [SessionReplayRunner.ToolOutcome]) -> SessionReplayRunner.ModelResponse = {
        iteration, _ in
        if name == "no_tool" {
          let who = inputs["name"] as? String ?? ""
          return SessionReplayRunner.ModelResponse(output: ["text": "hello \(who)"])
        }
        if iteration == 0 {
          let toolName = name == "tool_failure" ? "fail" : "add"
          return SessionReplayRunner.ModelResponse(
            toolRequests: [
              SessionReplayRunner.ToolRequest(
                requestId: "exec-1", toolCallId: "call-1", toolName: toolName,
                arguments: ["a": 2, "b": 3])
            ])
        }
        return SessionReplayRunner.ModelResponse(output: ["done": true])
      }

    let resolvePermission: (SessionReplayRunner.ToolRequest) -> Bool = { _ in
      name != "permission_denied"
    }

    let executeTool: (SessionReplayRunner.ToolRequest) throws -> SessionReplayRunner.ToolOutcome = {
      request in
      switch request.toolName {
      case "add":
        let a = request.arguments["a"] as? Int ?? 0
        let b = request.arguments["b"] as? Int ?? 0
        return SessionReplayRunner.ToolOutcome(success: true, result: a + b)
      default:
        throw VectorError("tool failed: \(request.toolName)")
      }
    }

    let journal = SessionReplayRunner.run(
      sessionId: sessionId,
      turnId: turnId,
      inputs: inputs,
      maxIterations: maxIterations,
      invokeModel: invokeModel,
      resolvePermission: resolvePermission,
      executeTool: executeTool)

    return journal.map(replayNormalizeRecord)
  }

  /// Project one durable ``SessionReplayRunner/Record`` to the flat,
  /// replay-comparable string form shared across every runtime.
  static func replayNormalizeRecord(_ record: SessionReplayRunner.Record) -> String {
    func str(_ value: Any?) -> String {
      switch value {
      case let bool as Bool:
        return bool ? "true" : "false"
      case let int as Int:
        return String(int)
      case let number as NSNumber:
        return number.stringValue
      case let string as String:
        return string
      case .none:
        return ""
      case .some(let other):
        return String(describing: other)
      }
    }

    switch record.scope {
    case "summary":
      return
        "summary:\(record.sessionId):\(str(record.payload["status"]))"
        + ":turns=\(str(record.payload["turns"])):checkpoints=\(str(record.payload["checkpoints"]))"
    case "session":
      if record.type == "session_end" {
        return
          "session:\(record.type):\(record.sessionId):\(record.turnId):\(str(record.payload["status"]))"
      }
      return "session:\(record.type):\(record.sessionId):\(record.turnId)"
    default:
      switch record.type {
      case "permission_requested":
        return "turn:\(record.type):\(record.iteration):\(str(record.payload["requestId"]))"
      case "permission_completed":
        return "turn:\(record.type):\(record.iteration):\(str(record.payload["approved"]))"
      case "tool_execution_start":
        return "turn:\(record.type):\(record.iteration):\(str(record.payload["toolName"]))"
      case "tool_execution_complete", "tool_result":
        var value =
          "turn:\(record.type):\(record.iteration):\(str(record.payload["toolName"]))"
          + ":\(str(record.payload["success"]))"
        let errorKind = str(record.payload["errorKind"])
        if !errorKind.isEmpty {
          value += ":\(errorKind)"
        }
        return value
      case "error":
        return "turn:\(record.type):\(record.iteration):\(str(record.payload["errorKind"]))"
      case "turn_end":
        return "turn:\(record.type):\(record.iteration):\(str(record.payload["status"]))"
      default:
        return "turn:\(record.type):\(record.iteration)"
      }
    }
  }

  // MARK: - TurnConformance.run

  /// Replays a vector's ``sequence`` as the agent loop's model callback, exactly
  /// like the Python ``_ScriptedModel``: each ``invoke`` returns the next scripted
  /// ``llm_response`` as a provider-agnostic ``ModelResponse`` and records that
  /// step's ``tool_results`` so ``dispatch`` can return them by ``tool_call_id``.
  final class ScriptedModel {
    private let sequence: [[String: Any]]
    private var index = 0
    private var results: [String: Any] = [:]

    init(_ sequence: [[String: Any]]) { self.sequence = sequence }

    func invoke(_ conversation: [[String: Any]]) -> AgentLoopEngine.ModelResponse {
      guard index < sequence.count else {
        return AgentLoopEngine.ModelResponse(content: nil)
      }
      let step = sequence[index]
      index += 1
      let message =
        ((step["llm_response"] as? [String: Any])?["choices"] as? [[String: Any]])?.first?[
          "message"]
        as? [String: Any] ?? [:]
      let rawToolCalls = message["tool_calls"] as? [[String: Any]]
      var toolCalls: [AgentLoopEngine.ToolCall] = []
      for tc in rawToolCalls ?? [] {
        let fn = tc["function"] as? [String: Any] ?? [:]
        toolCalls.append(
          AgentLoopEngine.ToolCall(
            id: tc["id"] as? String ?? "",
            name: fn["name"] as? String ?? "",
            arguments: fn["arguments"] as? String ?? ""))
      }
      results = [:]
      for tr in step["tool_results"] as? [[String: Any]] ?? [] {
        if let id = tr["tool_call_id"] as? String { results[id] = tr["result"] }
      }
      let content = message["content"] as? String
      return AgentLoopEngine.ModelResponse(
        content: content, toolCalls: toolCalls, rawToolCalls: rawToolCalls)
    }

    func dispatch(_ call: AgentLoopEngine.ToolCall) -> String {
      guard let result = results[call.id] else { return "" }
      if let text = result as? String { return text }
      return String(describing: result)
    }
  }

  /// Extract the scripted compaction summary from a vector's expectation, matching
  /// the Python ``_run_scripted_summary``. The summary prose is a model output;
  /// conformance sources it from ``expected.trimmed_messages`` (the summary system
  /// message) while the engine still performs all structural trimming.
  static func scriptedSummary(_ expected: [String: Any]) -> String? {
    for message in expected["trimmed_messages"] as? [[String: Any]] ?? [] {
      if let content = message["content"] as? String,
        content.hasPrefix(AgentLoopEngine.summaryPrefix)
      {
        return content
      }
    }
    return nil
  }

  static func runInvoke(_ input: Any?, _ context: VectorContext) -> Any? {
    let flags = input as? [String: Any] ?? [:]
    let expected = context.vector["expected"] as? [String: Any] ?? [:]

    let messages = flags["messages"] as? [[String: Any]] ?? []
    let toolFunctions = flags["tool_functions"] as? [String: Any] ?? [:]
    let sequence = context.vector["sequence"] as? [[String: Any]] ?? []
    let model = ScriptedModel(sequence)

    let guardrails = flags["guardrails"] as? [String: Any] ?? [:]
    let inputGuardrail = makeGuardrail(guardrails["input"] as? [String: Any])
    let outputGuardrail = makeResponseGuardrail(guardrails["output"] as? [String: Any])
    let toolGuardrail = makeToolGuardrail(guardrails["tool"] as? [String: Any])

    var steering: [AgentLoopEngine.SteeringMessage] = []
    if let items = (flags["steering"] as? [String: Any])?["messages"] as? [[String: Any]] {
      for item in items {
        steering.append(
          AgentLoopEngine.SteeringMessage(
            injectBeforeIteration: (item["inject_before_iteration"] as? NSNumber)?.intValue ?? 0,
            role: item["role"] as? String ?? "user",
            text: item["text"] as? String ?? ""))
      }
    }

    let cancelAt = (flags["cancel"] as? [String: Any])?["cancelled_at"] as? String
    let contextBudget = (flags["context_budget"] as? NSNumber)?.intValue
    let summary = scriptedSummary(expected)
    let summarize: (([[String: Any]]) -> String)? = summary.map { s in { _ in s } }

    let result = AgentLoopEngine.run(
      messages: messages,
      invokeModel: model.invoke,
      dispatchTool: model.dispatch,
      isToolRegistered: { toolFunctions[$0] != nil },
      inputGuardrail: inputGuardrail,
      outputGuardrail: outputGuardrail,
      toolGuardrail: toolGuardrail,
      steering: steering,
      cancelAt: cancelAt,
      contextBudget: contextBudget,
      summarize: summarize)

    var observed: [String: Any] = [
      "result": result.result ?? NSNull(),
      "iterations": result.iterations,
      "total_messages": result.totalMessages,
      "message_sequence": result.conversation,
      "tools_executed": result.toolsExecuted,
      "tool_execution_order": result.toolExecutionOrder,
      "denied_tools": result.deniedTools,
      "trimmed_messages": result.trimmedMessages ?? NSNull(),
      "events": result.events,
    ]

    if let assistantTC = result.conversation.first(where: { m in
      (m["role"] as? String) == "assistant"
        && (m["metadata"] as? [String: Any])?["tool_calls"] != nil
    }) {
      observed["assistant_tool_calls_message"] = assistantTC
    }

    if let toolMessage = result.conversation.first(where: { ($0["role"] as? String) == "tool" }) {
      // Named-field form uses list content; message_sequence uses string content.
      observed["tool_result_message"] = [
        "role": "tool",
        "content": [["type": "text", "text": toolMessage["content"] ?? NSNull()]],
        "metadata": toolMessage["metadata"] ?? NSNull(),
      ]
    }

    if let error = result.error { observed["error"] = error }
    if let errorType = result.errorType { observed["error_type"] = errorType }
    if let errorReason = result.errorReason { observed["error_reason"] = errorReason }

    // Annotation passthrough -- cross-runtime notes that are not behavioral
    // observations. Echo them so canonical equality holds without fabricating
    // engine output.
    for annotation in ["notes", "summary_contains"] {
      if let value = expected[annotation] { observed[annotation] = value }
    }

    return observed
  }

  static func makeGuardrail(_ cfg: [String: Any]?) -> (
    ([[String: Any]]) -> AgentLoopEngine.GuardrailDecision
  )? {
    guard let cfg else { return nil }
    return { _ in
      if (cfg["action"] as? String) == "deny" {
        return AgentLoopEngine.GuardrailDecision(allowed: false, reason: cfg["reason"] as? String)
      }
      return AgentLoopEngine.GuardrailDecision(allowed: true)
    }
  }

  static func makeResponseGuardrail(_ cfg: [String: Any]?)
    -> ((AgentLoopEngine.ModelResponse) -> AgentLoopEngine.GuardrailDecision)?
  {
    guard let cfg else { return nil }
    return { _ in
      if (cfg["action"] as? String) == "deny" {
        return AgentLoopEngine.GuardrailDecision(allowed: false, reason: cfg["reason"] as? String)
      }
      return AgentLoopEngine.GuardrailDecision(allowed: true)
    }
  }

  static func makeToolGuardrail(_ cfg: [String: Any]?)
    -> ((String, [String: Any]) -> AgentLoopEngine.GuardrailDecision)?
  {
    guard let cfg else { return nil }
    let deny = Set(cfg["deny_tools"] as? [String] ?? [])
    let reason = cfg["reason"] as? String
    return { name, _ in
      if deny.contains(name) {
        return AgentLoopEngine.GuardrailDecision(allowed: false, reason: reason)
      }
      return AgentLoopEngine.GuardrailDecision(allowed: true)
    }
  }

  /// Subsequence-match observed events against expected, mirroring the Python
  /// ``_run_match_events``: for each expected event scan forward for the next
  /// observed event of the same ``type``, then project its ``data`` onto the
  /// expected keys (or drop ``data`` when the expected event is type-only).
  static func runMatchEvents(_ observedEvents: [[String: Any]], _ expectedEvents: [[String: Any]])
    -> [[String: Any]]
  {
    var matched: [[String: Any]] = []
    var index = 0
    for expected in expectedEvents {
      let expectedType = expected["type"] as? String
      var found: [String: Any]? = nil
      while index < observedEvents.count {
        let candidate = observedEvents[index]
        index += 1
        if (candidate["type"] as? String) == expectedType {
          found = candidate
          break
        }
      }
      guard let found else { return observedEvents }
      if let expectedData = expected["data"] {
        matched.append([
          "type": expectedType ?? NSNull(),
          "data": project(found["data"], expectedData) ?? NSNull(),
        ])
      } else {
        matched.append(["type": expectedType ?? NSNull()])
      }
    }
    return matched
  }

  static func runNormalize(_ observed: Any?, _ context: VectorContext) -> Any? {
    guard let observedDict = observed as? [String: Any],
      let expected = context.vector["expected"] as? [String: Any]
    else { return observed }
    var projected: [String: Any] = [:]
    for key in expected.keys {
      if key == "events" {
        projected[key] = runMatchEvents(
          observedDict["events"] as? [[String: Any]] ?? [],
          expected["events"] as? [[String: Any]] ?? [])
      } else {
        projected[key] = project(observedDict[key], expected[key]) ?? NSNull()
      }
    }
    return projected
  }

  // MARK: - TurnConformance.runTurn

  static func runTurnInvoke(_ input: Any?, _ context: VectorContext) throws -> Any? {
    let flags = input as? [String: Any] ?? [:]
    let messages = try turnMessagesWithMemory(flags)
    let scripted = flags["model"] as? [[String: Any]] ?? []
    let toolOutputs = flags["toolOutputs"] as? [String: Any] ?? [:]
    let denyTools = Set(flags["denyTools"] as? [String] ?? [])
    let cancelBeforeRun = (flags["cancelBeforeRun"] as? Bool) ?? false

    let invokeModel: (Int, [TurnEngine.ToolResult]) -> TurnEngine.ModelTurn = { iteration, _ in
      guard iteration < scripted.count else { return TurnEngine.ModelTurn() }
      let turn = scripted[iteration]
      let toolCalls = (turn["tools"] as? [[String: Any]] ?? []).map { tc in
        TurnEngine.ToolCall(
          id: tc["id"] as? String ?? "",
          name: tc["name"] as? String ?? "",
          arguments: tc["arguments"] as? [String: Any] ?? [:])
      }
      return TurnEngine.ModelTurn(
        output: turn["output"],
        assistant: turn["assistant"] as? String,
        toolCalls: toolCalls,
        nextPortability: turn["nextPortability"] as? String,
        delegatedState: turn["delegatedState"] as? [Any])
    }

    let result = TurnEngine.run(
      messages: messages,
      invokeModel: invokeModel,
      resolvePermission: { !denyTools.contains($0.name) },
      executeTool: { toolOutputs[$0.id] },
      cancelBeforeRun: cancelBeforeRun)

    return [
      "status": result.status,
      "output": result.output ?? NSNull(),
      "iterations": result.iterations,
      "snapshots": result.snapshots,
      "snapshotStablePrefixes": result.snapshotStablePrefixes,
      "snapshotPortability": result.snapshotPortability,
      "commitPortability": result.commitPortability,
      "commitAssistantText": result.commitAssistantText,
      "delegatedState": result.delegatedStateCount,
      "toolResults": result.toolResults.count,
      "toolResultOrder": result.toolResultOrder,
      "eventKinds": result.events,
      "providerMessages": messages,
    ]
  }

  static func turnMessagesWithMemory(_ flags: [String: Any]) throws -> [[String: Any]] {
    var messages: [[String: Any]] = []
    if let memory = flags["memory"] as? [String: Any] {
      let store = try MemoryStore.load(memory["store"] ?? ["entries": []])
      let systemPrompt = formatForSystemPrompt(store)
      if !systemPrompt.isEmpty {
        messages.append(["role": "system", "content": systemPrompt])
      }
    }
    messages.append(contentsOf: flags["messages"] as? [[String: Any]] ?? [])
    return messages
  }
}
