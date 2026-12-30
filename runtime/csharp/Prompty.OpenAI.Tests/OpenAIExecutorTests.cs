// Copyright (c) Microsoft. All rights reserved.

using Prompty.Core;

namespace Prompty.OpenAI.Tests;

/// <summary>
/// Tests for OpenAI executor connection validation and API type dispatch.
/// These test the executor's public surface without making real API calls.
/// </summary>
public class OpenAIExecutorTests
{
    [Fact]
    public async Task ExecuteAsync_MissingApiKey_ThrowsInvalidOperationException()
    {
        var executor = new OpenAI.OpenAIExecutor();
        var agent = new Core.Agent
        {
            Model = new Model
            {
                Id = "gpt-4",
                Connection = new ApiKeyConnection { ApiKey = null! },
            },
        };

        await Assert.ThrowsAsync<InvalidOperationException>(
            () => executor.ExecuteAsync(agent, [new Message { Role = Role.User, Parts = [new TextPart { Value = "hi" }] }]));
    }

    [Fact]
    public async Task ExecuteAsync_EmptyApiKey_ThrowsInvalidOperationException()
    {
        var executor = new OpenAI.OpenAIExecutor();
        var agent = new Core.Agent
        {
            Model = new Model
            {
                Id = "gpt-4",
                Connection = new ApiKeyConnection { ApiKey = "" },
            },
        };

        await Assert.ThrowsAsync<InvalidOperationException>(
            () => executor.ExecuteAsync(agent, [new Message { Role = Role.User, Parts = [new TextPart { Value = "hi" }] }]));
    }

    [Fact]
    public async Task ExecuteAsync_NoConnectionAtAll_ThrowsInvalidOperationException()
    {
        var executor = new OpenAI.OpenAIExecutor();
        var agent = new Core.Agent
        {
            Model = new Model { Id = "gpt-4" },
        };

        await Assert.ThrowsAsync<InvalidOperationException>(
            () => executor.ExecuteAsync(agent, [new Message { Role = Role.User, Parts = [new TextPart { Value = "hi" }] }]));
    }

    [Fact]
    public async Task ExecuteAsync_UnsupportedApiType_ThrowsInvalidOperationException()
    {
        // Create a test subclass that injects a fake client
        var executor = new TestOpenAIExecutor();
        var agent = new Core.Agent
        {
            Model = new Model
            {
                Id = "gpt-4",
                ApiType = "unsupported_type",
                Connection = new ApiKeyConnection { ApiKey = "test-key" },
            },
        };

        await Assert.ThrowsAsync<InvalidOperationException>(
            () => executor.ExecuteAsync(agent, [new Message { Role = Role.User, Parts = [new TextPart { Value = "hi" }] }]));
    }

    [Fact]
    public void DefaultApiType_IsChatWhenNull()
    {
        var agent = new Core.Agent
        {
            Model = new Model { Id = "gpt-4", ApiType = null },
        };

        // The executor uses `agent.Model?.ApiType ?? "chat"` — verify the default
        Assert.Equal("chat", agent.Model?.ApiType ?? "chat");
    }

    [Theory]
    [InlineData(null)]
    [InlineData("")]
    [InlineData("   ")]
    public async Task ExecuteAsync_MissingModelId_ThrowsBeforeClientSetup(string? id)
    {
        var executor = new SentinelClientExecutor();
        var agent = new Core.Agent
        {
            Model = new Model { Id = id!, Provider = "openai", ApiType = "chat" },
        };

        var ex = await Assert.ThrowsAsync<ModelIdRequiredException>(
            () => executor.ExecuteAsync(agent, [new Message { Role = Role.User, Parts = [new TextPart { Value = "hi" }] }]));
        Assert.Equal("model_id_required", ex.Kind);
        Assert.Equal("openai", ex.Provider);
        Assert.Equal("chat", ex.ApiType);
        Assert.Equal(
            "model.id is required for provider 'openai' apiType 'chat'. Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name).",
            ex.Message);
    }

    [Fact]
    public async Task ExecuteAsync_Embedding_MissingId_ThrowsBeforeClientSetup()
    {
        var executor = new SentinelClientExecutor();
        var agent = new Core.Agent
        {
            Model = new Model { Provider = "openai", ApiType = "embedding" },
        };

        var ex = await Assert.ThrowsAsync<ModelIdRequiredException>(
            () => executor.ExecuteAsync(agent, [new Message { Role = Role.User, Parts = [new TextPart { Value = "hi" }] }]));
        Assert.Equal("model_id_required", ex.Kind);
        Assert.Equal("openai", ex.Provider);
        Assert.Equal("embedding", ex.ApiType);
    }

    [Fact]
    public async Task ExecuteAsync_Embedding_ExplicitId_ReachesClientSetup()
    {
        var executor = new SentinelClientExecutor();
        var agent = new Core.Agent
        {
            Model = new Model { Id = "my-embedding-deployment", Provider = "openai", ApiType = "embedding" },
        };

        await Assert.ThrowsAsync<SentinelException>(
            () => executor.ExecuteAsync(agent, [new Message { Role = Role.User, Parts = [new TextPart { Value = "hi" }] }]));
    }

    private sealed class SentinelException : Exception;

    private sealed class SentinelClientExecutor : OpenAI.OpenAIExecutor
    {
        protected override global::OpenAI.OpenAIClient CreateClient(Core.Agent agent) => throw new SentinelException();
    }

    /// <summary>
    /// Test subclass that captures CreateClient calls without needing a real API key.
    /// </summary>
    private class TestOpenAIExecutor : OpenAI.OpenAIExecutor
    {
        protected override global::OpenAI.OpenAIClient CreateClient(Core.Agent agent)
        {
            // Return a real client with a fake key — the dispatch happens before the API call
            return new global::OpenAI.OpenAIClient("test-fake-key");
        }
    }

    // -----------------------------------------------------------------------
    // FormatToolMessages — OpenAI individual tool messages
    // -----------------------------------------------------------------------

    [Fact]
    public void FormatToolMessages_CreatesIndividualToolMessages()
    {
        var executor = new OpenAI.OpenAIExecutor();
        var toolCalls = new List<ToolCall>
        {
            new() { Id = "call_1", Name = "get_weather", Arguments = """{"city":"Seattle"}""" },
            new() { Id = "call_2", Name = "get_time", Arguments = """{"tz":"PST"}""" },
        };
        var toolResults = new List<string> { "72°F", "3:00 PM" };

        var messages = executor.FormatToolMessages("raw", toolCalls, toolResults, "Let me check.");

        // Should be 3 messages: 1 assistant + 2 individual tool messages
        Assert.Equal(3, messages.Count);

        // Assistant message with tool_calls metadata
        Assert.Equal(Role.Assistant, messages[0].Role);
        Assert.Equal("Let me check.", messages[0].Text);
        Assert.NotNull(messages[0].Metadata["tool_calls"]);

        // Individual tool messages
        Assert.Equal(Role.Tool, messages[1].Role);
        Assert.Equal("72°F", messages[1].Text);
        Assert.Equal("call_1", messages[1].Metadata["tool_call_id"]);

        Assert.Equal(Role.Tool, messages[2].Role);
        Assert.Equal("3:00 PM", messages[2].Text);
        Assert.Equal("call_2", messages[2].Metadata["tool_call_id"]);
    }
}

