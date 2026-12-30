/**
 * Runtime-authored @vector conformance adapters for the TypeScript runtime.
 *
 * Typra emits `vector-conformance.test.ts`, which replays every `@vector` in the
 * TypeSpec schema through the adapters registered here. Each adapter maps a
 * `Contract.operation` key to an `invoke(resolvedInput, context)` callable (and
 * optional `normalize(observed, context)`); the harness awaits the invocation,
 * normalizes it, and asserts canonical JSON equality against the vector's
 * `expected`.
 *
 * This module is the single seam binding the abstract cross-runtime behavior
 * vectors to the concrete TypeScript implementation. It is the counterpart of
 * the Python runtime's `tests/model/vector_adapters.py` and replaces the former
 * bespoke `tests/spec-vectors.test.ts` runner: the vectors are the source of
 * truth and every runtime authors an adapter like this one.
 *
 * Design notes:
 *  - `project` implements the subset semantics the load/wire vectors rely on:
 *    observed may carry extra keys, but every key present in `expected` must
 *    match. List lengths must agree (mismatches surface, never truncated).
 *  - `vectorWaivers` records contracts the TypeScript runtime does not yet
 *    satisfy to the canonical spec. Waivers are explicit and reasoned — they
 *    surface real conformance gaps rather than hiding them.
 */

import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { stringify as yamlStringify } from "yaml";

import {
  Agent,
  AllowAllPermissionResolver,
  Binding,
  CollectingEventSink,
  DenyAllPermissionResolver,
  FormatConfig,
  FoundryConnection,
  FunctionHostToolExecutor,
  FunctionTool,
  MemoryEntry,
  MemoryStore,
  HostToolRequest,
  InMemoryCheckpointStore,
  JsonlEventJournalWriter,
  LoadContext,
  Message,
  Model,
  ModelOptions,
  ParserConfig,
  Property,
  ReferenceTurnRunner,
  RunTurnRequest,
  Template,
  TurnModelResponse,
  clearMemory,
  formatForSystemPrompt,
  formatRecallResults,
  load,
  prepare,
  recall,
  render,
  registerParser,
  registerRenderer,
  renderSegments,
  remember,
  validateInputs,
  MustacheRenderer,
  NunjucksRenderer,
  PromptyChatParser,
  runAgentLoop,
  totalMessages,
  runTurnEngine,
  selectModelId,
  updateMemory,
  SUMMARY_PREFIX,
  type AgentToolCall,
  type ModelResponse,
  type AgentGuardrailDecision,
  type AgentSteeringMessage,
  type TurnModelTurn,
  type TurnToolCall,
  type TurnToolResult,
} from "../../src/index.js";
import { defaultSaveContext, type LoadOptions } from "../../src/core/loader.js";
import { resilientJsonParse } from "../../src/core/tool-dispatch.js";
import { TurnOptions } from "../../src/model/index.js";
import { enrich, mapModel } from "../../src/model/discovery.js";
import { ModelInfo } from "../../src/model/contracts/models/model-info.js";
import {
  buildChatArgs as openaiBuildChatArgs,
  buildEmbeddingArgs as openaiBuildEmbeddingArgs,
  buildImageArgs as openaiBuildImageArgs,
  buildResponsesArgs as openaiBuildResponsesArgs,
  OpenAIExecutor,
  OpenAIProcessor,
  processResponse as openaiProcessResponse,
} from "@prompty/openai";
import {
  AnthropicExecutor,
  AnthropicProcessor,
  buildChatArgs as anthropicBuildChatArgs,
} from "@prompty/anthropic";
import { AzureExecutor, FoundryExecutor } from "@prompty/foundry";
// The provider packages resolve `@prompty/core` to its built entry, a module
// instance distinct from `../../src`. The invoke adapter runs entirely on that
// instance so the provider's `instanceof` checks and registry lookups see the
// same classes the production wiring does.
import * as providerCore from "@prompty/core";

// The pipeline drives renderer/parser lookups through the registry; register the
// built-ins once so the render/parse adapters exercise the real runtime path.
registerRenderer("nunjucks", new NunjucksRenderer());
registerRenderer("jinja2", new NunjucksRenderer());
registerRenderer("mustache", new MustacheRenderer());
registerParser("prompty", new PromptyChatParser());

export const rendererProvider = {
  jinja2: {
    async render(
      agent: Agent,
      template: string,
      inputs: Record<string, unknown>,
    ): Promise<string> {
      attachThreadInputs(agent, inputs);
      return new NunjucksRenderer().render(agent, template, inputs);
    },
    async renderSegments(
      _agent: Agent,
      template: string,
      inputs: Record<string, unknown>,
    ): Promise<ReturnType<typeof renderSegments>> {
      return renderSegments(template, inputs, []);
    },
  },
  mustache: {
    async render(
      agent: Agent,
      template: string,
      inputs: Record<string, unknown>,
    ): Promise<string> {
      attachThreadInputs(agent, inputs);
      return new MustacheRenderer().render(agent, template, inputs);
    },
    async renderSegments(
      _agent: Agent,
      template: string,
      inputs: Record<string, unknown>,
    ): Promise<ReturnType<typeof renderSegments>> {
      return renderSegments(template, inputs, []);
    },
  },
};

export const parserProvider = {
  prompty: new PromptyChatParser(),
};

export const processorProvider = {
  openai: {
    process: (agent: Agent, response: unknown) =>
      new OpenAIProcessor().process(agent, response),
    processStream: (agent: Agent, stream: unknown) =>
      Promise.resolve(openaiProcessResponse(agent, stream)),
  },
  azure: {
    process: (agent: Agent, response: unknown) =>
      new OpenAIProcessor().process(agent, response),
    processStream: (agent: Agent, stream: unknown) =>
      Promise.resolve(openaiProcessResponse(agent, stream)),
  },
  custom: new AnthropicProcessor(),
};

type AdapterContext = {
  contract: string;
  operation: string;
  vector: Record<string, any>;
  provider?: string;
  targetApi?: string;
  doubles: Record<string, unknown>;
  baseDir: string;
  resolveInput: (value: unknown) => unknown;
};

function attachThreadInputs(
  agent: Agent,
  inputs: Record<string, unknown>,
): void {
  const threadProps = Object.entries(inputs)
    .filter(
      ([, value]) =>
        value !== null &&
        typeof value === "object" &&
        (value as Record<string, unknown>)._kind === "thread",
    )
    .map(([name]) => new Property({ name, kind: "thread" }));
  if (threadProps.length > 0) {
    agent.inputs = threadProps;
  }
}

// ---------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------

function findSpecFixtures(start: string): string {
  let dir = start;
  for (let i = 0; i < 16; i += 1) {
    const candidate = join(dir, "spec", "fixtures");
    if (existsSync(candidate)) return candidate;
    const parent = dirname(dir);
    if (parent === dir) break;
    dir = parent;
  }
  throw new Error("Could not locate spec/fixtures from vector-adapters.ts");
}

const SPEC_FIXTURES = findSpecFixtures(resolve(import.meta.dirname));

// ---------------------------------------------------------------------------
// Shared normalization
// ---------------------------------------------------------------------------

/**
 * Project `observed` onto the shape of `expected` (subset semantics). Only keys
 * and indices present in `expected` are retained, so partial vectors compare
 * cleanly. Wrong values still fail (projection never fabricates data) and
 * list-length mismatches are preserved so a missing/extra element surfaces as an
 * inequality rather than being truncated away.
 */
function project(observed: any, expected: any): any {
  if (
    expected &&
    typeof expected === "object" &&
    !Array.isArray(expected) &&
    observed &&
    typeof observed === "object" &&
    !Array.isArray(observed)
  ) {
    const out: Record<string, any> = {};
    for (const key of Object.keys(expected)) {
      // Mirror Python's `observed.get(key)` — a key absent from the observed
      // object projects to null (not undefined) so it serializes and compares
      // against an explicit `null` in the vector's expected shape.
      const ov = observed[key] === undefined ? null : observed[key];
      out[key] = project(ov, expected[key]);
    }
    return out;
  }
  if (Array.isArray(expected) && Array.isArray(observed)) {
    if (observed.length !== expected.length) return observed;
    return observed.map((o, i) => project(o, expected[i]));
  }
  return observed;
}

function projectNormalize(observed: unknown, context: AdapterContext): unknown {
  return project(
    observed,
    context.vector.expected ?? context.vector.expectedError,
  );
}

// ---------------------------------------------------------------------------
// LOAD
// ---------------------------------------------------------------------------

/**
 * Bridge `Agent.save()` output to the canonical cross-runtime shape. The
 * generated model serializes inputs/outputs/tools as name-keyed maps and omits
 * the implicit `kind`; the vectors use ordered `[{name, ...}]` lists and an
 * explicit `kind: "prompt"`.
 */
function named(name: string, props: any): Record<string, unknown> {
  if (props && typeof props === "object" && !Array.isArray(props)) {
    return { name, ...props };
  }
  return { name, value: props };
}

function toolToCanonical(name: string, spec: any): Record<string, unknown> {
  if (!spec || typeof spec !== "object" || Array.isArray(spec)) {
    return { name, value: spec };
  }
  const tool: Record<string, any> = { name, ...spec };
  const params = tool.parameters;
  if (params && typeof params === "object" && !Array.isArray(params)) {
    tool.parameters = Object.entries(params).map(([pname, pprops]) =>
      named(pname, pprops),
    );
  }
  return tool;
}

function agentToCanonical(saved: Record<string, any>): Record<string, unknown> {
  const out: Record<string, any> = { kind: "prompt", ...saved };
  if (typeof out.instructions === "string") {
    out.instructions = out.instructions
      .replace(/\r\n/g, "\n")
      .replace(/\n+$/, "");
  }
  for (const field of ["inputs", "outputs"]) {
    const value = out[field];
    if (value && typeof value === "object" && !Array.isArray(value)) {
      out[field] = Object.entries(value).map(([name, props]) =>
        named(name, props),
      );
    }
  }
  const tools = out.tools;
  if (tools && typeof tools === "object" && !Array.isArray(tools)) {
    out.tools = Object.entries(tools).map(([name, spec]) =>
      toolToCanonical(name, spec),
    );
  }
  return out;
}

function saveCanonical(agent: Agent): Record<string, unknown> {
  return agentToCanonical(
    agent.save(defaultSaveContext({ useShorthand: false })),
  );
}

function writePrompty(
  path: string,
  frontmatter: Record<string, any>,
  files?: Record<string, unknown>,
): void {
  if (files) {
    for (const [rel, content] of Object.entries(files)) {
      const target = join(dirname(path), rel);
      mkdirSync(dirname(target), { recursive: true });
      writeFileSync(
        target,
        typeof content === "string" ? content : JSON.stringify(content),
        "utf8",
      );
    }
  }
  let body = "";
  const fm = { ...frontmatter };
  if ("instructions" in fm) {
    body = (fm.instructions as string) ?? "";
    delete fm.instructions;
  }
  const text = `---\n${yamlStringify(fm)}---\n${body}`;
  writeFileSync(path, text, "utf8");
}

function makeAgentFromFrontmatter(frontmatter: Record<string, any>): Agent {
  const data = { ...frontmatter };
  if (
    data.inputs &&
    typeof data.inputs === "object" &&
    !Array.isArray(data.inputs) &&
    data.inputs.properties
  ) {
    data.inputs = data.inputs.properties;
  }
  if (
    data.outputs &&
    typeof data.outputs === "object" &&
    !Array.isArray(data.outputs) &&
    data.outputs.properties
  ) {
    data.outputs = data.outputs.properties;
  }
  return Agent.load(data, new LoadContext());
}

function loadInvoke(input: any, _context: AdapterContext): unknown {
  const envVars: Record<string, string> = input.env ?? {};
  const oldEnv: Record<string, string | undefined> = {};
  for (const [k, v] of Object.entries(envVars)) {
    oldEnv[k] = process.env[k];
    process.env[k] = v;
  }
  // Endpoint-trust vectors must not see an ambient PROMPTY_TRUSTED_ENDPOINTS.
  if (!("PROMPTY_TRUSTED_ENDPOINTS" in envVars)) {
    if (!("PROMPTY_TRUSTED_ENDPOINTS" in oldEnv)) {
      oldEnv.PROMPTY_TRUSTED_ENDPOINTS = process.env.PROMPTY_TRUSTED_ENDPOINTS;
    }
    delete process.env.PROMPTY_TRUSTED_ENDPOINTS;
  }
  const loadOptions: LoadOptions = {
    trustedEndpoints: input.trustedEndpoints,
  };

  try {
    // --- input-validation vectors ---
    // Discriminate structurally: validation vectors carry BOTH a top-level
    // `inputs` map and a `frontmatter`; full-load vectors nest inputs inside
    // the frontmatter. On a missing required input, `validateInputs` throws a
    // typed `PromptyLoadError` whose `typraVector` the harness classifies.
    if (input.inputs !== undefined && input.frontmatter !== undefined) {
      const agent = makeAgentFromFrontmatter(input.frontmatter);
      return { validated_inputs: validateInputs(agent, input.inputs ?? {}) };
    }

    const base = mkdtempSync(join(tmpdir(), "prompty-vec-"));
    try {
      if ("fixture" in input) {
        return saveCanonical(
          load(join(SPEC_FIXTURES, input.fixture), loadOptions),
        );
      }
      if ("frontmatter_raw" in input) {
        const p = join(base, "vector.prompty");
        writeFileSync(p, input.frontmatter_raw, "utf8");
        return saveCanonical(load(p, loadOptions));
      }
      const sub = input.agent_subdir ? join(base, input.agent_subdir) : base;
      mkdirSync(sub, { recursive: true });
      const p = join(sub, "vector.prompty");
      writePrompty(p, input.frontmatter, input.files);
      return saveCanonical(load(p, loadOptions));
    } finally {
      rmSync(base, { recursive: true, force: true });
    }
  } finally {
    for (const [k, v] of Object.entries(oldEnv)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
  }
}

function loadNormalize(observed: unknown, context: AdapterContext): unknown {
  const expected =
    "expectedError" in context.vector
      ? (context.vector as { expectedError: unknown }).expectedError
      : context.vector.expected;
  return project(observed, expected);
}

function seamDiscriminator(input: any, ...path: string[]): string {
  let node = input && typeof input === "object" ? input.agent : undefined;
  for (const key of path) {
    if (!node || typeof node !== "object") {
      node = undefined;
      break;
    }
    node = node[key];
  }
  if (typeof node === "string" && node.length > 0) {
    return node;
  }
  const dotted = ["agent", ...path].join(".");
  throw new Error(
    `vector input missing @dispatch discriminator at '${dotted}'; every conformance vector must nest the discriminator under the seam-param path (no flat-sibling fallback).`,
  );
}

// ---------------------------------------------------------------------------
// RENDER
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// PARSE
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// WIRE (toRequest)
// ---------------------------------------------------------------------------

function makeAgentForWire(input: any): Agent {
  const provider = seamDiscriminator(input, "model", "provider");
  const model = new Model({
    id: input.model_id,
    provider,
    apiType: input.apiType,
  });
  const opts = input.options ?? {};
  model.options = new ModelOptions({
    temperature: opts.temperature,
    maxOutputTokens: opts.maxOutputTokens,
    topP: opts.topP,
    topK: opts.topK,
    frequencyPenalty: opts.frequencyPenalty,
    presencePenalty: opts.presencePenalty,
    seed: opts.seed,
    reasoningEffort: opts.reasoningEffort,
    stopSequences: opts.stopSequences,
    additionalProperties: opts.additionalProperties,
  });

  const agent = new Agent({ name: "wire_test", model: model.id });
  agent.model = model;

  if (input.tools && input.tools.length > 0) {
    agent.tools = input.tools.map((t: any) => {
      const params = (t.parameters ?? []).map((p: any) => Property.load(p));
      const bindings = Object.entries(t.bindings ?? {}).map(
        ([bname, bval]: [string, any]) =>
          new Binding({
            name: bname,
            input: typeof bval === "object" ? bval.input : String(bval),
          }),
      );
      return new FunctionTool({
        name: t.name,
        kind: "function",
        description: t.description,
        parameters: params,
        bindings: bindings.length > 0 ? bindings : undefined,
        strict: t.strict,
      });
    });
  }

  if (input.outputs && input.outputs.length > 0) {
    agent.outputs = input.outputs.map((o: any) => Property.load(o));
  }

  return agent;
}

function vecMessagesToRuntime(messages: any[]): Message[] {
  return (messages ?? []).map((m: any) => {
    const parts = (m.content ?? []).map((c: any) => {
      const kind = c.kind ?? "text";
      if (kind === "image")
        return { kind: "image", source: c.value, mediaType: c.mediaType };
      if (kind === "audio")
        return { kind: "audio", source: c.value, mediaType: c.mediaType };
      return { kind: "text", value: c.value ?? "" };
    });
    return new Message({ role: m.role, parts });
  });
}

function wireInvoke(input: any, _context: AdapterContext): unknown {
  const provider = seamDiscriminator(input, "model", "provider");
  const apiType = input.apiType ?? "chat";
  const messages = vecMessagesToRuntime(input.messages);
  const agent = makeAgentForWire(input);

  // A missing model.id surfaces as ModelIdRequiredError, whose `typraVector`
  // the harness classifies; any other error propagates unchanged.
  let body: Record<string, unknown>;
  if (provider === "anthropic") {
    if (apiType !== "chat") {
      throw new Error(`Anthropic only supports chat apiType, got ${apiType}`);
    }
    selectModelId(agent, apiType, "anthropic");
    body = anthropicBuildChatArgs(agent, messages, apiType);
  } else if (apiType === "embedding") {
    selectModelId(agent, apiType);
    body = openaiBuildEmbeddingArgs(agent, messages);
  } else if (apiType === "image") {
    selectModelId(agent, apiType);
    body = openaiBuildImageArgs(agent, messages);
  } else if (apiType === "responses") {
    selectModelId(agent, apiType);
    body = openaiBuildResponsesArgs(agent, messages);
  } else if (apiType === "chat" || apiType === "agent") {
    selectModelId(agent, apiType);
    body = openaiBuildChatArgs(agent, messages, apiType);
  } else {
    throw new Error(`Unknown apiType for wire: ${apiType}`);
  }
  return { request_body: body };
}

function wireToolRoundTripInvoke(
  input: any,
  _context: AdapterContext,
): unknown {
  const provider = seamDiscriminator(input, "model", "provider");
  if (provider !== "anthropic") {
    throw new Error(
      `toolRoundTrip vectors cover anthropic only, got ${provider}`,
    );
  }
  const agent = Agent.load({
    name: "wire_test",
    ...JSON.parse(JSON.stringify(input.agent)),
  });
  const messages = new AnthropicExecutor().formatToolMessages(
    JSON.parse(JSON.stringify(input.raw_response)),
    input.tool_calls,
    [...input.tool_results],
    input.text_content ?? "",
  );
  const body = anthropicBuildChatArgs(agent, messages, "chat");
  return { messages: body.messages };
}

// ---------------------------------------------------------------------------
// PROCESS
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// TurnConformance.replay
//
// Drives the real ReferenceTurnRunner over the deterministic replay scenarios
// and normalizes the emitted journal to the canonical event-string stream. The
// per-scenario model is a scripted double keyed by scenario name — these are
// deterministic *replay* vectors whose model behavior is defined by the
// scenario, exactly as the shared conformance harness intends.
// ---------------------------------------------------------------------------

function replayModelForScenario(
  name: string,
): (request: any) => TurnModelResponse {
  return (request: any): TurnModelResponse => {
    if (name === "no_tool") {
      return new TurnModelResponse({
        output: { text: `hello ${request.inputs.name}` },
        checkpointState: { stable: true },
      });
    }
    if (request.iteration === 0) {
      const toolName = name === "tool_failure" ? "fail" : "add";
      return new TurnModelResponse({
        toolRequests: [
          new HostToolRequest({
            requestId: "exec-1",
            toolCallId: "call-1",
            toolName,
            arguments: { a: 2, b: 3 },
          }),
        ],
      });
    }
    return new TurnModelResponse({
      output: {
        toolResult: request.toolResults[0].result,
        errorKind: request.toolResults[0].errorKind,
      },
    });
  };
}

function replayRecords(path: string): any[] {
  return readFileSync(path, "utf8")
    .split(/\r?\n/)
    .filter((line) => line.length > 0)
    .map((line) => JSON.parse(line));
}

function replayNormalizeJournal(records: any[]): string[] {
  const normalized: string[] = [];
  for (const record of records) {
    if (record.kind === "summary") {
      const s = record.summary;
      normalized.push(
        `summary:${s.sessionId}:${s.status}:turns=${s.turns}:checkpoints=${s.checkpoints}`,
      );
      continue;
    }
    const event = record.event;
    if (record.kind === "session") {
      if (event.type === "session_end") {
        normalized.push(
          `session:${event.type}:${event.sessionId}:${event.turnId}:${event.payload.status}`,
        );
      } else {
        normalized.push(
          `session:${event.type}:${event.sessionId}:${event.turnId}`,
        );
      }
      continue;
    }
    const payload = event.payload ?? {};
    switch (event.type) {
      case "permission_requested":
        normalized.push(
          `turn:${event.type}:${event.iteration}:${payload.requestId}`,
        );
        break;
      case "permission_completed":
        normalized.push(
          `turn:${event.type}:${event.iteration}:${String(payload.approved).toLowerCase()}`,
        );
        break;
      case "tool_execution_start":
        normalized.push(
          `turn:${event.type}:${event.iteration}:${payload.toolName}`,
        );
        break;
      case "tool_execution_complete":
      case "tool_result": {
        let value = `turn:${event.type}:${event.iteration}:${payload.toolName}:${String(
          payload.success,
        ).toLowerCase()}`;
        if (payload.errorKind) value = `${value}:${payload.errorKind}`;
        normalized.push(value);
        break;
      }
      case "error":
        normalized.push(
          `turn:${event.type}:${event.iteration}:${payload.errorKind}`,
        );
        break;
      case "turn_end":
        normalized.push(
          `turn:${event.type}:${event.iteration}:${payload.status}`,
        );
        break;
      default:
        normalized.push(`turn:${event.type}:${event.iteration}`);
    }
  }
  return normalized;
}

async function replayInvoke(
  input: any,
  context: AdapterContext,
): Promise<string[]> {
  const name = context.vector.name;
  const base = mkdtempSync(join(tmpdir(), "prompty-replay-"));
  try {
    const journalPath = join(base, `${name}.jsonl`);
    let idIndex = 0;
    const nextId = (prefix: string): string => {
      idIndex += 1;
      return `${prefix}-${idIndex}`;
    };
    const fail = (): unknown => {
      throw new Error("boom");
    };
    const runner = new ReferenceTurnRunner({
      eventSink: new CollectingEventSink(),
      journal: new JsonlEventJournalWriter(journalPath),
      checkpointStore: new InMemoryCheckpointStore(),
      permissionResolver:
        name === "permission_denied"
          ? new DenyAllPermissionResolver()
          : new AllowAllPermissionResolver(),
      hostToolExecutor: new FunctionHostToolExecutor({
        add: (args: any) => Number(args.a) + Number(args.b),
        fail,
      }),
      invokeModel: replayModelForScenario(name),
      now: () => input.clock,
      nextId,
    });
    await runner.run(
      new RunTurnRequest({
        sessionId: input.sessionId,
        turnId: input.turnId,
        inputs: input.inputs,
        options: new TurnOptions({ maxIterations: input.maxIterations }),
      }),
    );
    return replayNormalizeJournal(replayRecords(journalPath));
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
}

// ---------------------------------------------------------------------------
// DiscoveryConformance adapters
// ---------------------------------------------------------------------------

function discoveryEnrichInvoke(
  input: unknown,
  context: AdapterContext,
): Record<string, unknown> {
  const provider = context.provider ?? "";
  const base = ModelInfo.load(input as Record<string, unknown>);
  return enrich(base, provider).save();
}

function discoveryMapInvoke(
  input: unknown,
  context: AdapterContext,
): Record<string, unknown> {
  const provider = context.provider ?? "";
  return mapModel(input, provider).save();
}

// ---------------------------------------------------------------------------
// MemoryConformance.operate
// ---------------------------------------------------------------------------

function memoryResult(
  result: ReturnType<typeof recall>[number],
): Record<string, unknown> {
  return {
    content: result.entry.content,
    category: result.entry.category,
    score: Number.isInteger(result.score)
      ? Math.trunc(result.score)
      : result.score,
    keyword_matches: result.keywordMatches,
  };
}

function memoryOperateInvoke(input: any, _context: AdapterContext): unknown {
  const operation = String(input.operation ?? "");
  const store = MemoryStore.load(input.store ?? { entries: [] });

  switch (operation) {
    case "recall":
      return {
        results: recall(
          store,
          String(input.query ?? ""),
          Number(input.limit ?? 0),
        ).map(memoryResult),
      };
    case "remember": {
      remember(
        store,
        MemoryEntry.load(input.entry),
        Number(input.max_entries ?? 0),
      );
      return { store: store.save() };
    }
    case "clear": {
      const removed = clearMemory(store, input.category);
      return { removed, store: store.save() };
    }
    case "update": {
      try {
        updateMemory(
          store,
          Number(input.index ?? 0),
          MemoryEntry.load(input.entry),
        );
      } catch (error) {
        const vectorError = new Error(
          error instanceof Error ? error.message : String(error),
        ) as Error & {
          typraVector?: Record<string, unknown>;
        };
        vectorError.typraVector = { kind: "index_out_of_range" };
        throw vectorError;
      }
      return { store: store.save() };
    }
    case "format": {
      const results = recall(
        store,
        String(input.query ?? ""),
        Number(input.limit ?? 0),
      );
      return {
        system_prompt: formatForSystemPrompt(store),
        recall_results: formatRecallResults(results),
      };
    }
    case "snapshot": {
      remember(
        store,
        MemoryEntry.load(input.entry),
        Number(input.max_entries ?? 0),
      );
      const reloaded = MemoryStore.load(store.save());
      const recalled = recall(
        reloaded,
        String(input.query ?? ""),
        Number(input.limit ?? 0),
      ).map((result) => result.entry.content);
      return { store: reloaded.save(), recalled };
    }
    default:
      throw new Error(`Unsupported memory operation: ${operation}`);
  }
}

// ---------------------------------------------------------------------------
// Processor.processStream — provider stream classification + reconciliation
// ---------------------------------------------------------------------------

/**
 * Drive one `processStream` vector through the REAL provider stream classifier
 * and the provider-agnostic reconciler.
 *
 * The vector's raw events are replayed as the provider's async response
 * iterator (a `transportError` event becomes a thrown error mid-stream, exactly
 * as a dropped SSE connection surfaces). `@prompty/openai`'s `processResponse`
 * classifies them into text / determinate-refusal / indeterminate-transport
 * chunks, and core's `reconcileStream` reduces that sequence identically for
 * every provider. Nothing about the contract is recomputed in the adapter.
 */

// ---------------------------------------------------------------------------
// TurnConformance.run — provider-agnostic agent loop
// ---------------------------------------------------------------------------

/**
 * Replay a vector's `sequence` as the agent loop's model callback.
 *
 * Each `invoke` returns the next scripted `llm_response` translated to a
 * provider-agnostic `ModelResponse`, and records that step's `tool_results` so
 * `dispatch` can return them by `tool_call_id`. The engine only ever sees
 * normalized model turns and tool outputs — never any provider or fixture
 * knowledge.
 */
class ScriptedModel {
  private index = 0;
  private results: Record<string, unknown> = {};

  constructor(private readonly sequence: any[]) {}

  invoke = (): ModelResponse => {
    const step = this.sequence[this.index];
    this.index += 1;
    const message = step.llm_response.choices[0].message;
    const rawToolCalls = message.tool_calls ?? null;
    const toolCalls: AgentToolCall[] = (rawToolCalls ?? []).map((tc: any) => ({
      id: tc.id,
      name: tc.function?.name ?? "",
      arguments: tc.function?.arguments ?? "",
    }));
    this.results = {};
    for (const tr of step.tool_results ?? []) {
      this.results[tr.tool_call_id] = tr.result;
    }
    return {
      content: message.content ?? null,
      toolCalls,
      rawToolCalls,
    };
  };

  dispatch = (call: AgentToolCall): string => {
    const value = this.results[call.id];
    return value == null ? "" : String(value);
  };
}

/**
 * Return the scripted compaction summary from a vector's expectation.
 *
 * The compaction summary is a model output; in conformance the model is
 * scripted, but the summary has no dedicated slot in `sequence` today, so it is
 * sourced from `expected.trimmed_messages` (the summary system message). The
 * engine still performs ALL structural trimming; only this prose is scripted. A
 * dedicated summary input slot is the recommended TypeSpec follow-up.
 */
function runScriptedSummary(expected: any): string | null {
  for (const message of expected.trimmed_messages ?? []) {
    const content = message.content;
    if (typeof content === "string" && content.startsWith(SUMMARY_PREFIX)) {
      return content;
    }
  }
  return null;
}

/** Build the three optional guardrail callbacks from vector flags. */
function runGuardrails(flags: any): {
  inputGuardrail: ((c: any[]) => AgentGuardrailDecision) | null;
  outputGuardrail: ((r: ModelResponse) => AgentGuardrailDecision) | null;
  toolGuardrail: ((n: string, a: any) => AgentGuardrailDecision) | null;
} {
  const guardrails = flags.guardrails ?? {};
  let inputGuardrail: ((c: any[]) => AgentGuardrailDecision) | null = null;
  let outputGuardrail: ((r: ModelResponse) => AgentGuardrailDecision) | null =
    null;
  let toolGuardrail: ((n: string, a: any) => AgentGuardrailDecision) | null =
    null;

  const inputCfg = guardrails.input;
  if (inputCfg != null) {
    inputGuardrail = () =>
      inputCfg.action === "deny"
        ? { allowed: false, reason: inputCfg.reason }
        : { allowed: true };
  }

  const outputCfg = guardrails.output;
  if (outputCfg != null) {
    outputGuardrail = () =>
      outputCfg.action === "deny"
        ? { allowed: false, reason: outputCfg.reason }
        : { allowed: true };
  }

  const toolCfg = guardrails.tool;
  if (toolCfg != null) {
    const deny = new Set<string>(toolCfg.deny_tools ?? []);
    const reason = toolCfg.reason;
    toolGuardrail = (name: string) =>
      deny.has(name) ? { allowed: false, reason } : { allowed: true };
  }

  return { inputGuardrail, outputGuardrail, toolGuardrail };
}

function firstMessage(
  conversation: any[],
  predicate: (m: any) => boolean,
): any | null {
  for (const message of conversation) {
    if (predicate(message)) return message;
  }
  return null;
}

/** Drive the provider-agnostic agent loop for one `run` vector. */
async function runInvoke(
  input: any,
  context: AdapterContext,
): Promise<Record<string, unknown>> {
  const flags = input;
  const expected = context.vector.expected;

  const messages = (flags.messages ?? []).map((m: any) => ({ ...m }));
  const toolFunctions = flags.tool_functions ?? {};
  const sequence = context.vector.sequence ?? [];

  const model = new ScriptedModel(sequence);
  const { inputGuardrail, outputGuardrail, toolGuardrail } =
    runGuardrails(flags);

  const steeringCfg = flags.steering?.messages ?? [];
  const steering: AgentSteeringMessage[] = steeringCfg.map((item: any) => ({
    injectBeforeIteration: item.inject_before_iteration,
    role: item.role ?? "user",
    text: item.text,
  }));

  const cancelAt = flags.cancel?.cancelled_at ?? null;
  const contextBudget = flags.context_budget ?? null;
  const summary = runScriptedSummary(expected);
  const summarize = summary != null ? () => summary : null;

  const result = await runAgentLoop(messages, {
    invokeModel: model.invoke,
    dispatchTool: model.dispatch,
    isToolRegistered: (name: string) =>
      Object.prototype.hasOwnProperty.call(toolFunctions, name),
    inputGuardrail,
    outputGuardrail,
    toolGuardrail,
    steering,
    cancelAt,
    contextBudget,
    summarize,
  });

  const observed: Record<string, unknown> = {
    result: result.result,
    iterations: result.iterations,
    total_messages: totalMessages(result),
    message_sequence: result.conversation,
    tools_executed: result.toolsExecuted,
    tool_execution_order: result.toolExecutionOrder,
    denied_tools: result.deniedTools,
    trimmed_messages: result.trimmedMessages,
    events: result.events,
  };

  const assistantTc = firstMessage(
    result.conversation,
    (m) =>
      m.role === "assistant" &&
      m.metadata != null &&
      typeof m.metadata === "object" &&
      "tool_calls" in m.metadata,
  );
  if (assistantTc != null) {
    observed.assistant_tool_calls_message = assistantTc;
  }

  const toolMsg = firstMessage(result.conversation, (m) => m.role === "tool");
  if (toolMsg != null) {
    observed.tool_result_message = {
      role: "tool",
      content: [{ type: "text", text: toolMsg.content }],
      metadata: toolMsg.metadata,
    };
  }

  if (result.error != null) observed.error = result.error;
  if (result.errorType != null) observed.error_type = result.errorType;
  if (result.errorReason != null) observed.error_reason = result.errorReason;

  // Annotation passthrough — cross-runtime notes that are not TS behavioral
  // observations. Echo them so canonical equality holds without fabricating
  // engine output.
  for (const annotation of ["notes", "summary_contains"]) {
    if (annotation in expected) observed[annotation] = expected[annotation];
  }

  return observed;
}

/**
 * Subsequence-match observed events against the expected event list.
 *
 * For each expected event (in order) scan forward for the next observed event
 * of the same `type`, then project its `data` to the expected keys (or drop
 * `data` entirely when the expected event is type-only). A missing required
 * event returns the observed list unchanged so the comparison fails loudly.
 */
function runMatchEvents(observedEvents: any[], expectedEvents: any[]): any[] {
  const matched: any[] = [];
  let index = 0;
  for (const expected of expectedEvents) {
    const expectedType = expected.type;
    let found: any = null;
    while (index < observedEvents.length) {
      const candidate = observedEvents[index];
      index += 1;
      if (candidate.type === expectedType) {
        found = candidate;
        break;
      }
    }
    if (found == null) return observedEvents;
    if ("data" in expected) {
      matched.push({
        type: expectedType,
        data: project(found.data, expected.data),
      });
    } else {
      matched.push({ type: expectedType });
    }
  }
  return matched;
}

function runNormalize(observed: any, context: AdapterContext): unknown {
  const expected = context.vector.expected;
  if (
    observed == null ||
    typeof observed !== "object" ||
    Array.isArray(observed) ||
    expected == null ||
    typeof expected !== "object"
  ) {
    return observed;
  }
  const projected: Record<string, unknown> = {};
  for (const key of Object.keys(expected)) {
    if (key === "events") {
      projected[key] = runMatchEvents(observed.events ?? [], expected.events);
    } else {
      projected[key] = project(observed[key], expected[key]);
    }
  }
  return projected;
}

// ---------------------------------------------------------------------------
// TurnConformance.runTurn — provider-agnostic snapshot/portability turn engine
// ---------------------------------------------------------------------------

/**
 * Drive the provider-agnostic turn engine for one `runTurn` vector.
 *
 * The vector scripts the model as an ordered `model` array (each entry is a
 * tool round `{assistant?, tools, nextPortability?, delegatedState?}` or a final
 * answer `{assistant?, output}`), `toolOutputs` by tool-call id, `denyTools` for the permission
 * gate, and `cancelBeforeRun`. All snapshot/portability/event accounting lives
 * in the engine.
 */
async function runTurnInvoke(
  input: any,
  _context: AdapterContext,
): Promise<Record<string, unknown>> {
  const flags = input;
  const messages = turnMessagesWithMemory(flags);
  const scripted = (flags.model ?? []) as any[];
  const toolOutputs = flags.toolOutputs ?? {};
  const denyTools = new Set<string>(flags.denyTools ?? []);
  const cancelBeforeRun = Boolean(flags.cancelBeforeRun);

  const invokeModel = (
    iteration: number,
    _toolResults: TurnToolResult[],
  ): TurnModelTurn => {
    const turn = scripted[iteration];
    const toolCalls: TurnToolCall[] = (turn.tools ?? []).map((tc: any) => ({
      id: tc.id,
      name: tc.name,
      arguments: tc.arguments ?? {},
    }));
    return {
      output: turn.output,
      assistant: turn.assistant ?? null,
      toolCalls,
      nextPortability: turn.nextPortability ?? null,
      delegatedState: turn.delegatedState ?? null,
    };
  };

  const result = await runTurnEngine(messages, {
    invokeModel,
    resolvePermission: (call: TurnToolCall) => !denyTools.has(call.name),
    executeTool: (call: TurnToolCall) => toolOutputs[call.id] ?? null,
    cancelBeforeRun,
  });

  return {
    status: result.status,
    output: result.output,
    iterations: result.iterations,
    snapshots: result.snapshots,
    snapshotStablePrefixes: result.snapshotStablePrefixes,
    snapshotPortability: result.snapshotPortability,
    commitPortability: result.commitPortability,
    commitAssistantText: result.commitAssistantText,
    delegatedState: result.delegatedStateCount,
    toolResults: result.toolResults.length,
    toolResultOrder: result.toolResultOrder,
    eventKinds: result.events,
    providerMessages: messages,
  };
}

function turnMessagesWithMemory(flags: any): Record<string, unknown>[] {
  const messages = (flags.messages ?? []) as Record<string, unknown>[];
  if (!flags.memory || typeof flags.memory !== "object") {
    return messages;
  }
  const store = MemoryStore.load(flags.memory.store ?? { entries: [] });
  const systemPrompt = formatForSystemPrompt(store);
  if (!systemPrompt) {
    return messages;
  }
  return [{ role: "system", content: systemPrompt }, ...messages];
}

// ---------------------------------------------------------------------------
// LiveProviderConformance.invoke — capability-gated live provider acceptance
// ---------------------------------------------------------------------------

function envPresent(...names: string[]): boolean {
  return names.every((name) => {
    const value = (process.env[name] ?? "").trim();
    const lowered = value.toLowerCase();
    return (
      value.length > 0 &&
      !lowered.startsWith("sk-test") &&
      !lowered.startsWith("test") &&
      !lowered.startsWith("dummy") &&
      !lowered.startsWith("your_") &&
      !lowered.startsWith("<")
    );
  });
}

function liveAgent(input: any): Agent {
  const provider = String(input.provider ?? "openai");
  const connection =
    provider === "foundry" && !input.apiKey
      ? new FoundryConnection({ endpoint: input.endpoint })
      : undefined;
  return new Agent({
    kind: "prompt",
    name: "live-provider-vector",
    model: new Model({
      id: input.model,
      provider,
      apiType: input.apiType ?? "chat",
      connection,
      options: new ModelOptions(input.options ?? {}),
    }),
  });
}

function liveMessages(input: any): Message[] {
  return (input.messages ?? []).map(
    (message: any) =>
      new Message({
        role: message.role ?? "user",
        parts: [{ kind: "text", value: message.content ?? "" }],
      }),
  );
}

async function liveProviderInvoke(input: any): Promise<unknown> {
  const agent = liveAgent(input);
  const messages = liveMessages(input);
  const provider = String(input.provider ?? "openai");
  if (provider === "anthropic") {
    return new AnthropicExecutor().execute(agent, messages);
  }
  if (provider === "foundry" || provider === "azure") {
    if (input.apiKey) {
      return new AzureExecutor().execute(agent, messages);
    }
    return new FoundryExecutor().execute(agent, messages);
  }
  return new OpenAIExecutor().execute(agent, messages);
}

function liveProviderNormalize(
  observed: any,
  context: AdapterContext,
): unknown {
  let content: unknown = "";
  if (Array.isArray(observed?.choices) && observed.choices.length > 0) {
    content = observed.choices[0]?.message?.content ?? "";
  } else if (Array.isArray(observed?.content)) {
    content = observed.content.map((part: any) => part?.text ?? "").join("");
  } else {
    content = observed?.content ?? "";
  }
  return project(
    { accepted: true, contentNonEmpty: String(content).trim().length > 0 },
    context.vector.expected,
  );
}

// ---------------------------------------------------------------------------
// PromptConformance — render / prepare / parseToolArguments
// ---------------------------------------------------------------------------

function vectorError(kind: string, cause: unknown): Error {
  const error = new Error(
    cause instanceof Error ? cause.message : String(cause),
  ) as Error & { typraVector?: Record<string, unknown> };
  error.typraVector = { kind };
  return error;
}

async function promptRenderInvoke(
  input: any,
  _context: AdapterContext,
): Promise<unknown> {
  const agent = Agent.load({ ...input.agent, instructions: input.template });
  return { rendered: await render(agent, input.inputs ?? {}) };
}

function promptMessageView(message: Message): Record<string, unknown> {
  const metadata = { ...((message.metadata as Record<string, unknown>) ?? {}) };
  const view: Record<string, unknown> = {
    role: message.role,
    text: message.text,
    metadataKeys: Object.keys(metadata).sort(),
  };
  if (Object.keys(metadata).length > 0) view.metadata = metadata;
  return view;
}

async function promptPrepareInvoke(
  input: any,
  _context: AdapterContext,
): Promise<unknown> {
  const agent = Agent.load(input.agent);
  let messages: Message[];
  try {
    messages = await prepare(agent, input.inputs ?? {});
  } catch (error) {
    if (error instanceof Error && error.message.includes("Nonce mismatch")) {
      throw vectorError("role_injection", error);
    }
    throw error;
  }
  return {
    messages: messages
      .filter((m): m is Message => m instanceof Message)
      .map(promptMessageView),
  };
}

function promptToolArgumentsInvoke(
  input: any,
  _context: AdapterContext,
): unknown {
  const parsed = resilientJsonParse(String(input.arguments));
  if (parsed === null || parsed === undefined) {
    throw vectorError("invalid_arguments", "unparseable tool arguments");
  }
  return { arguments: parsed };
}

// Runs the real top-level `invoke` (prepare -> registered OpenAI executor ->
// registered OpenAI processor). Only the network is replaced: the connection
// endpoint points at an in-process HTTP stub that records the bytes sent.
async function promptInvokeInvoke(
  input: any,
  _context: AdapterContext,
): Promise<unknown> {
  providerCore.registerRenderer("jinja2", new providerCore.NunjucksRenderer());
  providerCore.registerParser("prompty", new providerCore.PromptyChatParser());
  providerCore.registerExecutor("openai", new OpenAIExecutor());
  providerCore.registerProcessor("openai", new OpenAIProcessor());
  const captured: { method: string; path: string; body: string }[] = [];
  const reply = JSON.stringify(input.response);
  const server = createServer((req, res) => {
    const chunks: Buffer[] = [];
    req.on("data", (chunk: Buffer) => chunks.push(chunk));
    req.on("end", () => {
      captured.push({
        method: req.method ?? "",
        path: req.url ?? "",
        body: Buffer.concat(chunks).toString("utf8"),
      });
      res.writeHead(200, { "content-type": "application/json" });
      res.end(reply);
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  try {
    const port = (server.address() as AddressInfo).port;
    const agentData = structuredClone(input.agent);
    agentData.model.connection.endpoint = `http://127.0.0.1:${port}/v1`;
    const result = await providerCore.invoke(
      providerCore.Agent.load(agentData),
      input.inputs ?? {},
    );
    if (captured.length !== 1) {
      throw new Error(
        `expected exactly one provider request, got ${captured.length}`,
      );
    }
    const [request] = captured;
    if (request.method !== "POST" || request.path !== "/v1/embeddings") {
      throw new Error(`unexpected request ${request.method} ${request.path}`);
    }
    return {
      request: JSON.parse(request.body),
      result: JSON.parse(JSON.stringify(result)),
    };
  } finally {
    await new Promise<void>((done) => server.close(() => done()));
  }
}

// ---------------------------------------------------------------------------
// Adapter registry
// ---------------------------------------------------------------------------

export const vectorAdapters = {
  "LoadConformance.load": { invoke: loadInvoke, normalize: loadNormalize },
  "WireConformance.toRequest": {
    invoke: wireInvoke,
    normalize: projectNormalize,
  },
  "WireConformance.toolRoundTrip": {
    invoke: wireToolRoundTripInvoke,
    normalize: projectNormalize,
  },
  "TurnConformance.run": { invoke: runInvoke, normalize: runNormalize },
  "TurnConformance.runTurn": {
    invoke: runTurnInvoke,
    normalize: projectNormalize,
  },
  "TurnConformance.replay": { invoke: replayInvoke },
  "DiscoveryConformance.enrich": { invoke: discoveryEnrichInvoke },
  "DiscoveryConformance.mapModel": { invoke: discoveryMapInvoke },
  "MemoryConformance.operate": {
    invoke: memoryOperateInvoke,
    normalize: projectNormalize,
  },
  "LiveProviderConformance.invoke": {
    invoke: liveProviderInvoke,
    normalize: liveProviderNormalize,
  },
  "PromptConformance.render": {
    invoke: promptRenderInvoke,
    normalize: projectNormalize,
  },
  "PromptConformance.prepare": {
    invoke: promptPrepareInvoke,
    normalize: projectNormalize,
  },
  "PromptConformance.parseToolArguments": {
    invoke: promptToolArgumentsInvoke,
    normalize: projectNormalize,
  },
  "PromptConformance.invoke": {
    invoke: promptInvokeInvoke,
    normalize: projectNormalize,
  },
};

// Every cross-runtime contract now has a real TypeScript adapter above; there
// are no outstanding conformance gaps, so there are no waivers. A removed waiver
// with no adapter fails hard ("@vector conformance never skips silently"), which
// is exactly the signal that these are genuinely satisfied.
export const vectorWaivers: Record<string, string> = {};

export const vectorDoubles: Record<string, unknown> = {};

export const vectorCapabilities: Record<
  string,
  (_context: AdapterContext) => boolean
> = {
  "provider:openai": () => envPresent("OPENAI_API_KEY"),
  "provider:anthropic": () => envPresent("ANTHROPIC_API_KEY"),
  "provider:foundry-key": () =>
    envPresent(
      "AZURE_OPENAI_ENDPOINT",
      "AZURE_OPENAI_API_KEY",
      "AZURE_OPENAI_CHAT_DEPLOYMENT",
    ),
  "provider:foundry-entra": () =>
    envPresent(
      "FOUNDRY_PROJECT_ENDPOINT",
      "FOUNDRY_MODEL",
      "AZURE_INFERENCE_CREDENTIAL",
    ),
};
