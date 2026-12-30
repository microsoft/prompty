// Copyright (c) Microsoft. All rights reserved.

#pragma warning disable OPENAI001 // Responses API is in preview

using System.ClientModel;
using System.ClientModel.Primitives;
using System.Runtime.CompilerServices;
using System.Text.Json.Nodes;
using OpenAI;
using OpenAI.Chat;
using OpenAI.Embeddings;
using OpenAI.Images;
using OpenAI.Responses;
using Prompty.Core;

namespace Prompty.OpenAI;

/// <summary>
/// Executes LLM calls against the OpenAI API.
/// Dispatches on apiType: chat (default), responses, embedding, image.
/// Registered under key "openai".
/// </summary>
public class OpenAIExecutor : IExecutor
{
    public async Task<object> ExecuteAsync(Core.Agent agent, List<Message> messages)
    {
        var apiType = agent.Model?.ApiType ?? "chat";
        // §7.0: select before any client/auth/URL setup so a missing id fails as model_id_required.
        var model = ModelSelection.SelectModelId(agent, apiType);
        var client = CreateClient(agent);
        // additionalProperties.stream is canonical; legacy Metadata["stream"] is the fallback.
        var streaming = Streaming.IsRequested(agent);

        return apiType switch
        {
            "chat" when streaming => ExecuteChatStreamAsync(client, model, agent, messages),
            "chat" => await ExecuteChatAsync(client, model, agent, messages),
            "responses" when streaming => ExecuteResponsesStreamAsync(client, model, agent, messages),
            "responses" => await ExecuteResponsesAsync(client, model, agent, messages),
            "embedding" => await ExecuteEmbeddingAsync(client, model, messages),
            "image" => await ExecuteImageAsync(client, model, messages),
            _ => throw new InvalidOperationException($"Unsupported API type: {apiType}"),
        };
    }

    protected virtual OpenAIClient CreateClient(Core.Agent agent)
    {
        var conn = agent.Model?.Connection;

        // §11.1: ReferenceConnection → look up pre-configured client from registry
        if (conn is Core.ReferenceConnection refConn)
        {
            var client = Core.ConnectionRegistry.Get(refConn.Name!)
                ?? throw new InvalidOperationException(
                    $"Connection '{refConn.Name}' not found in ConnectionRegistry. " +
                    $"Call ConnectionRegistry.Register(\"{refConn.Name}\", client) first.");
            return (OpenAIClient)client;
        }

        string? apiKey = null;
        string? endpoint = null;

        if (conn is Core.ApiKeyConnection keyConn)
        {
            apiKey = keyConn.ApiKey;
            endpoint = keyConn.Endpoint;
        }
        else
        {
            var kind = conn?.Kind ?? "unknown";
            throw new InvalidOperationException(
                $"Connection kind '{kind}' is not supported by the OpenAI executor. " +
                "Use 'key' (with apiKey) or 'reference' (with ConnectionRegistry).");
        }

        if (string.IsNullOrEmpty(apiKey))
            throw new InvalidOperationException(
                "OpenAI API key is required. Set model.connection.apiKey or ${env:OPENAI_API_KEY}.");

        if (!string.IsNullOrEmpty(endpoint))
        {
            var options = new OpenAIClientOptions { Endpoint = new Uri(endpoint) };
            return new OpenAIClient(new ApiKeyCredential(apiKey), options);
        }

        return new OpenAIClient(apiKey);
    }

    private static async Task<object> ExecuteChatAsync(
        OpenAIClient client, string model, Core.Agent agent, List<Message> messages)
    {
        var chatClient = client.GetChatClient(model);
        var chatMessages = messages.Select(WireFormat.MessageToWire).ToList();
        var options = WireFormat.BuildOptions(agent);

        var result = await chatClient.CompleteChatAsync(chatMessages, options);
        return result.Value;
    }

    private static PromptyStream ExecuteChatStreamAsync(
        OpenAIClient client, string model, Core.Agent agent, List<Message> messages)
    {
        var chatClient = client.GetChatClient(model);
        var chatMessages = messages.Select(WireFormat.MessageToWire).ToList();
        var options = WireFormat.BuildOptions(agent);

        async IAsyncEnumerable<object> StreamChunks([EnumeratorCancellation] CancellationToken ct = default)
        {
            var stream = chatClient.CompleteChatStreamingAsync(chatMessages, options, ct);
            await foreach (var update in stream)
            {
                yield return update;
            }
        }

        return new PromptyStream(StreamChunks());
    }

    // -----------------------------------------------------------------------
    // Responses API
    // -----------------------------------------------------------------------

    private static async Task<object> ExecuteResponsesAsync(
        OpenAIClient client, string model, Core.Agent agent, List<Message> messages)
    {
        var responsesClient = client.GetResponsesClient();
        var options = WireFormat.BuildResponsesOptions(model, agent, messages);
        var result = await responsesClient.CreateResponseAsync(options);
        return result.Value;
    }

    private static PromptyStream ExecuteResponsesStreamAsync(
        OpenAIClient client, string model, Core.Agent agent, List<Message> messages)
    {
        var responsesClient = client.GetResponsesClient();
        var options = WireFormat.BuildResponsesOptions(model, agent, messages);
        options.StreamingEnabled = true;

        async IAsyncEnumerable<object> StreamChunks([EnumeratorCancellation] CancellationToken ct = default)
        {
            var stream = responsesClient.CreateResponseStreamingAsync(options, ct);
            await foreach (var update in stream)
            {
                yield return update;
            }
        }

        return new PromptyStream(StreamChunks());
    }

    // -----------------------------------------------------------------------
    // Embedding / Image
    // -----------------------------------------------------------------------

    private static async Task<object> ExecuteEmbeddingAsync(
        OpenAIClient client, string model, List<Message> messages)
    {
        var embeddingClient = client.GetEmbeddingClient(model);
        var inputs = WireFormat.EmbeddingInputs(messages);
        // §7.2: one text input goes on the wire as a scalar string, several as an
        // array. The typed SDK overloads always send an array, so send the spec
        // body through the protocol method and keep the typed collection result.
        var body = new JsonObject
        {
            ["model"] = model,
            ["input"] = inputs.Count == 1
                ? JsonValue.Create(inputs[0])
                : new JsonArray(inputs.Select(i => (JsonNode?)JsonValue.Create(i)).ToArray()),
        };
        var result = await embeddingClient.GenerateEmbeddingsAsync(
            BinaryContent.Create(BinaryData.FromString(body.ToJsonString())));
        return ModelReaderWriter.Read<OpenAIEmbeddingCollection>(result.GetRawResponse().Content)
            ?? throw new InvalidOperationException("Empty embedding response");
    }

    private static async Task<object> ExecuteImageAsync(
        OpenAIClient client, string model, List<Message> messages)
    {
        var imageClient = client.GetImageClient(model);
        var prompt = messages.LastOrDefault()?.Text ?? "";
        var result = await imageClient.GenerateImageAsync(prompt);
        return result.Value;
    }

    // -----------------------------------------------------------------------
    // FormatToolMessages — OpenAI / Chat + Responses wire format
    // -----------------------------------------------------------------------

    /// <inheritdoc />
    public virtual List<Message> FormatToolMessages(
        object rawResponse,
        List<ToolCall> toolCalls,
        List<string> toolResults,
        string? textContent = null)
    {
        var messages = new List<Message>();

        // For Responses API: echo back original function_call items then add outputs
        if (rawResponse is ResponseResult responsesResult)
        {
            var functionCalls = responsesResult.OutputItems
                .OfType<FunctionCallResponseItem>()
                .ToList();

            // Echo each function_call item as a passthrough message
            foreach (var fc in functionCalls)
            {
                messages.Add(new Message
                {
                    Role = Role.Assistant,
                    Parts = [],
                    Metadata = new Dictionary<string, object?> { ["responses_function_call"] = (ResponseItem)fc },
                });
            }

            // Add function_call_output for each tool result
            for (var i = 0; i < toolCalls.Count; i++)
            {
                messages.Add(new Message
                {
                    Role = Role.Tool,
                    Parts = [new TextPart { Value = toolResults[i] }],
                    Metadata = new Dictionary<string, object?>
                    {
                        ["tool_call_id"] = toolCalls[i].Id,
                        ["name"] = toolCalls[i].Name,
                    },
                });
            }

            return messages;
        }

        // --- Chat Completions: Assistant message with tool_calls metadata ---
        var assistantParts = string.IsNullOrEmpty(textContent)
            ? new List<ContentPart>()
            : new List<ContentPart> { new TextPart { Value = textContent } };

        messages.Add(new Message
        {
            Role = Role.Assistant,
            Parts = assistantParts,
            Metadata = new Dictionary<string, object?> { ["tool_calls"] = toolCalls.ToList() },
        });

        // --- One tool message per result ---
        for (var i = 0; i < toolCalls.Count; i++)
        {
            messages.Add(new Message
            {
                Role = Role.Tool,
                Parts = [new TextPart { Value = toolResults[i] }],
                Metadata = new Dictionary<string, object?>
                {
                    ["tool_call_id"] = toolCalls[i].Id,
                    ["name"] = toolCalls[i].Name,
                },
            });
        }

        return messages;
    }
}
