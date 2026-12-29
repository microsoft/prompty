export * from "./types.js";
export * from "./interfaces.js";
export * from "./registry.js";
export * from "./connections.js";
export { load, defaultSaveContext, type LoadOptions } from "./loader.js";
export { PromptyLoadError, type LoadErrorKind } from "./errors.js";
export {
  MODEL_ID_MISSING_EMBEDDING_DEFAULT,
  ModelIdRequiredError,
  selectModelId,
  resolveModelIdForCall,
  type ModelSelection,
} from "./model-selection.js";
export {
  isTrustedEndpoint,
  checkConnectionTrust,
  BUILTIN_TRUSTED_ENDPOINTS,
  TRUSTED_ENDPOINTS_ENV,
} from "./endpoint-trust.js";
export {
  validateInputs,
  render,
  parse,
  process,
  prepare,
  run,
  turn,
  invoke,
  resolveBindings,
  ExecuteError,
  StreamFailureError,
  type TurnOptions,
  type InvokeOptions,
} from "./pipeline.js";
export {
  type ToolHandler,
  ToolHandlerError,
  registerTool,
  getTool,
  clearTools,
  registerToolHandler,
  getToolHandler,
  clearToolHandlers,
  dispatchTool,
  resilientJsonParse,
  extractFirstJsonBlock,
} from "./tool-dispatch.js";
export {
  type AgentEventType,
  type EventCallback,
  emitEvent,
} from "./agent-events.js";
export { CancelledError, checkCancellation } from "./cancellation.js";
export {
  estimateChars,
  summarizeDropped,
  trimToContextWindow,
  formatDroppedMessages,
} from "./context.js";
export {
  type GuardrailResult,
  GuardrailError,
  type InputGuardrail,
  type OutputGuardrail,
  type ToolGuardrail,
  type GuardrailsOptions,
  Guardrails,
} from "./guardrails.js";
export { Steering } from "./steering.js";
export {
  tool,
  bindTools,
  type ToolOptions,
  type ToolParameter,
  type ToolFunction,
} from "./tool-decorator.js";
export {
  type StructuredResult,
  StructuredResultSymbol,
  createStructuredResult,
  isStructuredResult,
  cast,
} from "./structured.js";

// Provider-agnostic conformance engines (TurnConformance.run / runTurn,
// Processor.processStream). These own the observable contracts the @vector
// suite asserts; providers supply only wire translation.
export {
  DEFAULT_MAX_ITERATIONS as AGENT_LOOP_DEFAULT_MAX_ITERATIONS,
  SUMMARY_PREFIX,
  runAgentLoop,
  totalMessages,
  type AgentLoopResult,
  type AgentToolCall,
  type ModelResponse,
  type GuardrailDecision,
  type SteeringMessage,
  type RunAgentLoopOptions,
} from "./agent-loop-engine.js";
export {
  PORTABILITY_PORTABLE,
  PORTABILITY_DELEGATED,
  runTurnEngine,
  type TurnResult,
  type TurnToolCall,
  type TurnModelTurn,
  type TurnToolResult,
  type RunTurnEngineOptions,
} from "./turn-engine.js";
export {
  reconcileStream,
  type StreamReconciliation,
} from "./stream-reconcile.js";
export {
  addMemory,
  clearMemory,
  coreMemories,
  evictToCap,
  formatForSystemPrompt,
  formatRecallResults,
  recall,
  remember,
  removeMemory,
  updateContent,
  updateMemory,
  type MemoryPort,
  type ScoredMemory,
} from "./memory.js";
