import "@typra/emitter";
import "../contracts/models/discovery.tsp";
import "../contracts/models/model.tsp";
import "../contracts/models/usage.tsp";

using Prompty.Contracts.Models;
namespace Prompty;

// ModelInfo → OpenAI model-list response field names.
@@knownAs(ModelInfo.id, "openai", "id");
@@knownAs(ModelInfo.ownedBy, "openai", "owned_by");

// ============================================================================
// OpenAI Chat Completions API wire mappings
// https://platform.openai.com/docs/api-reference/chat/create
// ============================================================================

// ModelOptions → OpenAI parameter names
// Identity mappings included so strict toWire() knows which fields OpenAI supports
@@knownAs(ModelOptions.temperature, "openai", "temperature");
@@knownAs(ModelOptions.maxOutputTokens, "openai", "max_completion_tokens");
@@knownAs(ModelOptions.frequencyPenalty, "openai", "frequency_penalty");
@@knownAs(ModelOptions.presencePenalty, "openai", "presence_penalty");
@@knownAs(ModelOptions.topP, "openai", "top_p");
@@knownAs(ModelOptions.topK, "openai", "top_k");
@@knownAs(ModelOptions.stopSequences, "openai", "stop");
@@knownAs(ModelOptions.seed, "openai", "seed");
@@knownAs(ModelOptions.allowMultipleToolCalls, "openai", "parallel_tool_calls");
@@knownAs(ModelOptions.reasoningEffort, "openai", "reasoning_effort");

// ModelOptions → OpenAI Responses API parameter names
@@knownAs(ModelOptions.temperature, "responses", "temperature");
@@knownAs(ModelOptions.maxOutputTokens, "responses", "max_output_tokens");
@@knownAs(ModelOptions.topP, "responses", "top_p");
// The Responses API nests reasoning effort as `reasoning: { effort }` and
// rejects the flat Chat Completions `reasoning_effort` key with a 400.
@@knownAs(ModelOptions.reasoningEffort, "responses", #["reasoning", "effort"]);

// TokenUsage → OpenAI usage field names
@@knownAs(TokenUsage.promptTokens, "openai", "prompt_tokens");
@@knownAs(TokenUsage.completionTokens, "openai", "completion_tokens");
@@knownAs(TokenUsage.totalTokens, "openai", "total_tokens");

// InvocationUsage → OpenAI terminal streaming usage field names
@@knownAs(InvocationUsage.inputTokens, "openai", "prompt_tokens");
@@knownAs(InvocationUsage.outputTokens, "openai", "completion_tokens");
@@knownAs(InvocationUsage.totalTokens, "openai", "total_tokens");
