// Copyright (c) Microsoft. All rights reserved.

using Prompty.Core;

namespace Prompty.Anthropic.Tests;

/// <summary>
/// Tests for Anthropic executor connection validation and message formatting.
/// </summary>
public class AnthropicExecutorTests
{
    [Fact]
    public async Task ExecuteAsync_MissingApiKey_ThrowsInvalidOperationException()
    {
        var executor = new Anthropic.AnthropicExecutor();
        var agent = new Core.Agent
        {
            Model = new Model
            {
                Id = "claude-sonnet-4-20250514",
                Connection = new ApiKeyConnection { ApiKey = null! },
            },
        };

        await Assert.ThrowsAsync<InvalidOperationException>(
            () => executor.ExecuteAsync(agent, [new Message { Role = Role.User, Parts = [new TextPart { Value = "hi" }] }]));
    }

    [Fact]
    public async Task ExecuteAsync_EmptyApiKey_ThrowsInvalidOperationException()
    {
        var executor = new Anthropic.AnthropicExecutor();
        var agent = new Core.Agent
        {
            Model = new Model
            {
                Id = "claude-sonnet-4-20250514",
                Connection = new ApiKeyConnection { ApiKey = "" },
            },
        };

        await Assert.ThrowsAsync<InvalidOperationException>(
            () => executor.ExecuteAsync(agent, [new Message { Role = Role.User, Parts = [new TextPart { Value = "hi" }] }]));
    }

    [Fact]
    public async Task ExecuteAsync_NoConnection_ThrowsInvalidOperationException()
    {
        var executor = new Anthropic.AnthropicExecutor();
        var agent = new Core.Agent
        {
            Model = new Model { Id = "claude-sonnet-4-20250514" },
        };

        await Assert.ThrowsAsync<InvalidOperationException>(
            () => executor.ExecuteAsync(agent, [new Message { Role = Role.User, Parts = [new TextPart { Value = "hi" }] }]));
    }

    [Fact]
    public async Task ExecuteAsync_MissingModelId_ThrowsModelIdRequired()
    {
        var executor = new Anthropic.AnthropicExecutor();
        var agent = new Core.Agent
        {
            Model = new Model { Provider = "anthropic", Connection = new ApiKeyConnection { ApiKey = "k" } },
        };

        var ex = await Assert.ThrowsAsync<ModelIdRequiredException>(
            () => executor.ExecuteAsync(agent, [new Message { Role = Role.User, Parts = [new TextPart { Value = "hi" }] }]));
        Assert.Equal("anthropic", ex.Provider);
        Assert.Equal("chat", ex.ApiType);
    }

    [Fact]
    public void OutputSchemaToWire_WithOutputs_ReturnsOutputConfig()
    {
        var agent = TestHelpers.CreateAgent(
            provider: "anthropic",
            outputs:
            [
                new Property { Name = "name", Kind = "string" },
                new Property { Name = "age", Kind = "integer" },
            ]);

        var config = Anthropic.AnthropicExecutor.OutputSchemaToWire(agent);

        Assert.NotNull(config);
        Assert.True(config.ContainsKey("format"));
        var format = config["format"] as Dictionary<string, object?>;
        Assert.NotNull(format);
        Assert.Equal("json_schema", format["type"]);
        Assert.True(format.ContainsKey("schema"));
    }

    [Fact]
    public void OutputSchemaToWire_NoOutputs_ReturnsNull()
    {
        var agent = TestHelpers.CreateAgent(provider: "anthropic");

        var config = Anthropic.AnthropicExecutor.OutputSchemaToWire(agent);

        Assert.Null(config);
    }

    // -----------------------------------------------------------------------
    // FormatToolMessages — Anthropic batching
    // -----------------------------------------------------------------------

    [Fact]
    public void FormatToolMessages_BatchesToolResultsIntoSingleUserMessage()
    {
        var executor = new Anthropic.AnthropicExecutor();
        var toolCalls = new List<ToolCall>
        {
            new() { Id = "call_1", Name = "get_weather", Arguments = """{"city":"Seattle"}""" },
            new() { Id = "call_2", Name = "get_time", Arguments = """{"tz":"PST"}""" },
        };
        var toolResults = new List<string> { "72°F", "3:00 PM" };

        var messages = executor.FormatToolMessages("raw", toolCalls, toolResults, "Let me check.");

        // Should be 2 messages: assistant + single user message (NOT 3)
        Assert.Equal(2, messages.Count);

        // Assistant message preserves text + tool_use content blocks
        Assert.Equal(Role.Assistant, messages[0].Role);
        Assert.Equal("Let me check.", messages[0].Text);
        var content = Assert.IsType<List<Dictionary<string, object?>>>(messages[0].Metadata["content"]);
        Assert.Equal(3, content.Count); // 1 text + 2 tool_use
        Assert.Equal("text", content[0]["type"]);
        Assert.Equal("tool_use", content[1]["type"]);
        Assert.Equal("tool_use", content[2]["type"]);

        // Single user message with batched tool_result blocks
        Assert.Equal(Role.User, messages[1].Role);
        var toolResultBlocks = Assert.IsType<List<Dictionary<string, object?>>>(messages[1].Metadata["tool_results"]);
        Assert.Equal(2, toolResultBlocks.Count);
        Assert.Equal("tool_result", toolResultBlocks[0]["type"]);
        Assert.Equal("call_1", toolResultBlocks[0]["tool_use_id"]);
        Assert.Equal("72°F", toolResultBlocks[0]["content"]);
        Assert.Equal("tool_result", toolResultBlocks[1]["type"]);
        Assert.Equal("call_2", toolResultBlocks[1]["tool_use_id"]);
        Assert.Equal("3:00 PM", toolResultBlocks[1]["content"]);
    }

    [Fact]
    public void FormatToolMessages_NoTextContent_OmitsTextBlock()
    {
        var executor = new Anthropic.AnthropicExecutor();
        var toolCalls = new List<ToolCall>
        {
            new() { Id = "call_1", Name = "fn", Arguments = "{}" },
        };
        var toolResults = new List<string> { "result" };

        var messages = executor.FormatToolMessages("raw", toolCalls, toolResults);

        var content = Assert.IsType<List<Dictionary<string, object?>>>(messages[0].Metadata["content"]);
        Assert.Single(content); // Only tool_use, no text block
        Assert.Equal("tool_use", content[0]["type"]);
    }

    [Fact]
    public void BuildRequestBody_RebuiltToolRound_SendsToolUseAndToolResultBlocks()
    {
        // Without a usable raw response the formatter rebuilds the blocks; the request must
        // still carry them, or Claude never sees its own tool_use and loops forever.
        var executor = new Anthropic.AnthropicExecutor();
        var agent = TestHelpers.CreateAgent(provider: "anthropic");
        var toolCalls = new List<ToolCall>
        {
            new() { Id = "toolu_1", Name = "get_weather", Arguments = """{"city":"Seattle"}""" },
        };

        var messages = executor.FormatToolMessages("raw", toolCalls, ["72F"], "Checking.");
        var body = executor.BuildRequestBody(agent, messages, stream: false);
        var json = System.Text.Json.JsonSerializer.SerializeToElement(body["messages"]);

        Assert.Equal(2, json.GetArrayLength());
        var assistant = json[0];
        Assert.Equal("assistant", assistant.GetProperty("role").GetString());
        var blocks = assistant.GetProperty("content");
        Assert.Equal("text", blocks[0].GetProperty("type").GetString());
        Assert.Equal("tool_use", blocks[1].GetProperty("type").GetString());
        Assert.Equal("toolu_1", blocks[1].GetProperty("id").GetString());
        Assert.Equal("Seattle", blocks[1].GetProperty("input").GetProperty("city").GetString());

        var user = json[1];
        Assert.Equal("user", user.GetProperty("role").GetString());
        var result = Assert.Single(user.GetProperty("content").EnumerateArray());
        Assert.Equal("tool_result", result.GetProperty("type").GetString());
        Assert.Equal("toolu_1", result.GetProperty("tool_use_id").GetString());
        Assert.Equal("72F", result.GetProperty("content").GetString());
    }

    [Fact]
    public async Task ExecuteAsync_AdditionalPropertiesStream_FromPromptyFile_Streams()
    {
        const string sse =
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hi\"}}\n\n" +
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";

        var probe = new System.Net.Sockets.TcpListener(System.Net.IPAddress.Loopback, 0);
        probe.Start();
        var port = ((System.Net.IPEndPoint)probe.LocalEndpoint).Port;
        probe.Stop();

        using var listener = new System.Net.HttpListener();
        listener.Prefixes.Add($"http://localhost:{port}/");
        listener.Start();
        System.Text.Json.JsonDocument? requestBody = null;
        var server = Task.Run(async () =>
        {
            var ctx = await listener.GetContextAsync();
            using (var reader = new StreamReader(ctx.Request.InputStream))
                requestBody = System.Text.Json.JsonDocument.Parse(await reader.ReadToEndAsync());
            var bytes = System.Text.Encoding.UTF8.GetBytes(sse);
            ctx.Response.ContentType = "text/event-stream";
            ctx.Response.ContentLength64 = bytes.Length;
            await ctx.Response.OutputStream.WriteAsync(bytes);
            ctx.Response.Close();
        });

        var path = Path.Combine(AppContext.BaseDirectory, $"stream-{Guid.NewGuid():N}.prompty");
        File.WriteAllText(path, $"""
            ---
            name: anthropic-stream-option
            model:
              id: claude-sonnet-4-20250514
              provider: anthropic
              apiType: chat
              connection:
                kind: key
                apiKey: test-key
                endpoint: http://localhost:{port}
              options:
                additionalProperties:
                  stream: true
            ---
            user:
            Hi
            """);
        try
        {
            var agent = PromptyLoader.Load(path);
            var messages = new List<Message> { new() { Role = Role.User, Parts = [new TextPart { Value = "Hi" }] } };

            var result = await new Anthropic.AnthropicExecutor().ExecuteAsync(agent, messages);

            var stream = Assert.IsType<PromptyStream>(result);
            var events = new List<object>();
            await foreach (var evt in stream)
                events.Add(evt);
            await server;

            Assert.Equal(2, events.Count);
            Assert.True(requestBody!.RootElement.GetProperty("stream").GetBoolean());
        }
        finally
        {
            File.Delete(path);
        }
    }
}

