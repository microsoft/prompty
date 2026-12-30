/**
 * Anthropic executor — sends messages to Anthropic Messages API.
 *
 * Dispatches on `agent.model.apiType`: only `chat` is supported
 * (Anthropic has no embedding or image APIs).
 * The agent loop (tool-call iteration) is handled by the pipeline,
 * not the executor.
 *
 * @module
 */

import Anthropic from "@anthropic-ai/sdk";
import type { Agent } from "@prompty/core";
import {
  ApiKeyConnection,
  ReferenceConnection,
  PromptyStream,
  Message,
  text,
} from "@prompty/core";
import type { Executor } from "@prompty/core";
import { getConnection, selectModelId } from "@prompty/core";
import { traceSpan, sanitizeValue } from "@prompty/core";
import { buildChatArgs } from "./wire.js";

export class AnthropicExecutor implements Executor {
  async execute(agent: Agent, messages: Message[]): Promise<unknown> {
    return traceSpan("AnthropicExecutor", async (emit) => {
      emit("signature", "prompty.anthropic.executor.AnthropicExecutor.invoke");
      emit("inputs", { data: messages });

      const apiType = agent.model?.apiType ?? "chat";
      // Select the model before any client/auth setup (spec §7.0).
      selectModelId(agent, apiType, "anthropic");

      const client = this.resolveClient(agent);
      const clientName = "Anthropic";

      // Trace client construction
      await traceSpan(clientName, async (ctorEmit) => {
        ctorEmit("signature", `${clientName}.ctor`);
        const conn = agent.model?.connection;
        if (conn instanceof ReferenceConnection) {
          ctorEmit("inputs", { source: "reference", name: conn.name });
        } else {
          ctorEmit("inputs", sanitizeValue("ctor", this.clientKwargs(agent)));
        }
        ctorEmit("result", clientName);
      });

      const result = await this.executeApiCall(
        client,
        clientName,
        agent,
        messages,
        apiType,
      );
      emit("result", result);
      return result;
    });
  }

  /** Dispatch to the appropriate API and trace the call. */
  private async executeApiCall(
    client: Anthropic,
    clientName: string,
    agent: Agent,
    messages: Message[],
    apiType: string,
  ): Promise<unknown> {
    switch (apiType) {
      case "chat": {
        const args = buildChatArgs(agent, messages);
        const isStreaming = !!args.stream;

        return traceSpan("create", async (callEmit) => {
          callEmit("signature", `${clientName}.messages.create`);
          callEmit("inputs", sanitizeValue("create", args));

          if (isStreaming) {
            const stream = client.messages.stream(
              args as unknown as Parameters<typeof client.messages.stream>[0],
            );
            return new PromptyStream(
              `${clientName}Executor`,
              stream as unknown as AsyncIterable<unknown>,
            );
          }

          const result = await client.messages.create(
            args as unknown as Parameters<typeof client.messages.create>[0],
          );
          callEmit("result", result);
          return result;
        });
      }
      default:
        throw new Error(
          `Unsupported apiType "${apiType}" for Anthropic. ` +
            `Anthropic only supports "chat" (Messages API).`,
        );
    }
  }

  formatToolMessages(
    rawResponse: unknown,
    toolCalls: { id: string; name: string; arguments: string }[],
    toolResults: string[],
    textContent = "",
  ): Message[] {
    const messages: Message[] = [];

    // Assistant message with ALL content blocks (text + tool_use). Replay the
    // response's own blocks verbatim (spec §9.4) so interleaved text and
    // thinking signatures survive; rebuild only when they are unavailable.
    const rawContent: Record<string, unknown>[] =
      responseContentBlocks(rawResponse) ?? [];
    if (rawContent.length === 0) {
      if (textContent) rawContent.push({ type: "text", text: textContent });
      for (const tc of toolCalls) {
        rawContent.push({
          type: "tool_use",
          id: tc.id,
          name: tc.name,
          input: tc.arguments ? JSON.parse(tc.arguments) : {},
        });
      }
    }
    messages.push(
      new Message({
        role: "assistant",
        parts: textContent ? [text(textContent)] : [],
        metadata: { content: rawContent },
      }),
    );

    // Single user message with batched tool_result blocks
    const toolResultBlocks = toolCalls.map((tc, i) => ({
      type: "tool_result",
      tool_use_id: tc.id,
      content: toolResults[i],
    }));
    messages.push(
      new Message({
        role: "user",
        parts: [],
        metadata: { tool_results: toolResultBlocks },
      }),
    );

    return messages;
  }

  protected resolveClient(agent: Agent): Anthropic {
    const conn = agent.model?.connection;

    if (conn instanceof ReferenceConnection) {
      return getConnection(conn.name) as Anthropic;
    }

    const kwargs = this.clientKwargs(agent);

    return new Anthropic(kwargs);
  }

  protected clientKwargs(agent: Agent): Record<string, unknown> {
    const kwargs: Record<string, unknown> = {};
    const conn = agent.model?.connection;

    if (conn instanceof ApiKeyConnection) {
      if (conn.apiKey) kwargs.apiKey = conn.apiKey;
      if (conn.endpoint) kwargs.baseURL = conn.endpoint;
    } else if (conn) {
      throw new Error(
        `Connection kind '${conn.kind}' is not supported by the Anthropic executor. ` +
          `Use 'key' for API key auth or 'reference' with registerConnection() for pre-configured clients.`,
      );
    }

    return kwargs;
  }
}

function responseContentBlocks(
  rawResponse: unknown,
): Record<string, unknown>[] | undefined {
  if (!rawResponse || typeof rawResponse !== "object") return undefined;
  const content = (rawResponse as { content?: unknown }).content;
  if (!Array.isArray(content) || content.length === 0) return undefined;
  if (!content.every((b) => b !== null && typeof b === "object"))
    return undefined;
  return JSON.parse(JSON.stringify(content)) as Record<string, unknown>[];
}
