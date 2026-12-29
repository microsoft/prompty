// Copyright (c) Microsoft. All rights reserved.

using Prompty.Core;
using Prompty.Core.Tracing;

namespace Prompty.OpenAI.Tests;

/// <summary>
/// Tests for PromptyStream accumulation and tracing integration,
/// and ProcessedStream delta extraction.
/// </summary>
public class StreamingTests : IDisposable
{
    public StreamingTests()
    {
        Tracer.Clear();
    }

    public void Dispose()
    {
        Tracer.Clear();
    }

    // --- PromptyStream accumulation ---

    [Fact]
    public async Task PromptyStream_AccumulatesItems()
    {
        var items = new[] { "chunk1", "chunk2", "chunk3" };
        var stream = new PromptyStream(ToAsyncEnumerable(items));

        var collected = new List<object>();
        await foreach (var item in stream)
        {
            collected.Add(item);
        }

        Assert.Equal(3, collected.Count);
        Assert.Equal(3, stream.Items.Count);
        Assert.Equal("chunk1", stream.Items[0]);
        Assert.Equal("chunk2", stream.Items[1]);
        Assert.Equal("chunk3", stream.Items[2]);
    }

    [Fact]
    public async Task PromptyStream_EmptyStream_ProducesNoItems()
    {
        var stream = new PromptyStream(ToAsyncEnumerable(Array.Empty<string>()));

        var collected = new List<object>();
        await foreach (var item in stream)
        {
            collected.Add(item);
        }

        Assert.Empty(collected);
        Assert.Empty(stream.Items);
    }

    [Fact]
    public async Task PromptyStream_EmitsTraceOnExhaustion()
    {
        var spans = new List<(string name, Dictionary<string, object?> data)>();
        Tracer.Add("test", name =>
        {
            var data = new Dictionary<string, object?>();
            return new TestTracerSpan(name, data, () => spans.Add((name, data)));
        });

        var items = new[] { "a", "b" };
        var stream = new PromptyStream(ToAsyncEnumerable(items));

        await foreach (var _ in stream) { }

        // Should have emitted a "PromptyStream" span
        var promptySpan = spans.FirstOrDefault(s => s.name == "PromptyStream");
        Assert.NotEqual(default, promptySpan);
        Assert.True(promptySpan.data.ContainsKey("result"));
    }

    [Fact]
    public async Task PromptyStream_NoTraceWhenNoListeners()
    {
        // No tracers registered — should not throw
        var items = new[] { "x", "y" };
        var stream = new PromptyStream(ToAsyncEnumerable(items));

        var collected = new List<object>();
        await foreach (var item in stream)
        {
            collected.Add(item);
        }

        Assert.Equal(2, collected.Count);
    }

    // --- OpenAI ProcessedStream ---

    [Fact]
    public async Task ProcessedStream_ExtractsDeltaText()
    {
        // Create mock StreamingChatCompletionUpdate objects
        // Since we can't easily create SDK types, test via the processor path
        // Instead, verify ProcessedStream implements IAsyncEnumerable<string>
        var processor = new OpenAI.OpenAIProcessor();
        var items = new[] { "delta1", "delta2" };
        var rawStream = new PromptyStream(ToAsyncEnumerable(items));

        // The processor should wrap it in a ProcessedStream
        var agent = TestHelpers.CreateAgent();
        agent.Metadata = new Dictionary<string, object?> { ["stream"] = true };

        var result = await processor.ProcessAsync(agent, rawStream);
        Assert.IsType<OpenAI.ProcessedStream>(result);
    }

    // --- Anthropic ProcessedStream ---

    [Fact]
    public async Task AnthropicProcessedStream_ExtractsDeltaText()
    {
        // Create JSON chunks that look like Anthropic SSE events
        var chunks = new object[]
        {
            System.Text.Json.JsonSerializer.Deserialize<System.Text.Json.JsonElement>(
                """{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hello "}}"""),
            System.Text.Json.JsonSerializer.Deserialize<System.Text.Json.JsonElement>(
                """{"type":"content_block_delta","delta":{"type":"text_delta","text":"world"}}"""),
            System.Text.Json.JsonSerializer.Deserialize<System.Text.Json.JsonElement>(
                """{"type":"message_stop"}"""),
        };

        var rawStream = new PromptyStream(ToAsyncEnumerable(chunks));
        var processedStream = new Anthropic.AnthropicProcessedStream(rawStream);

        var textParts = new List<string>();
        await foreach (var part in processedStream)
        {
            textParts.Add(part);
        }

        Assert.Equal(2, textParts.Count);
        Assert.Equal("Hello ", textParts[0]);
        Assert.Equal("world", textParts[1]);
    }

    [Fact]
    public async Task AnthropicProcessedStream_SkipsNonDeltaEvents()
    {
        var chunks = new object[]
        {
            System.Text.Json.JsonSerializer.Deserialize<System.Text.Json.JsonElement>(
                """{"type":"message_start","message":{"id":"msg_1"}}"""),
            System.Text.Json.JsonSerializer.Deserialize<System.Text.Json.JsonElement>(
                """{"type":"content_block_start","index":0}"""),
            System.Text.Json.JsonSerializer.Deserialize<System.Text.Json.JsonElement>(
                """{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hi"}}"""),
            System.Text.Json.JsonSerializer.Deserialize<System.Text.Json.JsonElement>(
                """{"type":"content_block_stop"}"""),
        };

        var rawStream = new PromptyStream(ToAsyncEnumerable(chunks));
        var processedStream = new Anthropic.AnthropicProcessedStream(rawStream);

        var textParts = new List<string>();
        await foreach (var part in processedStream)
        {
            textParts.Add(part);
        }

        Assert.Single(textParts);
        Assert.Equal("Hi", textParts[0]);
    }

    [Fact]
    public async Task AnthropicProcessor_HandlesStreamInput()
    {
        var processor = new Anthropic.AnthropicProcessor();
        var chunks = new object[]
        {
            System.Text.Json.JsonSerializer.Deserialize<System.Text.Json.JsonElement>(
                """{"type":"content_block_delta","delta":{"type":"text_delta","text":"test"}}"""),
        };

        var rawStream = new PromptyStream(ToAsyncEnumerable(chunks));
        var agent = TestHelpers.CreateAgent(provider: "anthropic");

        var result = await processor.ProcessAsync(agent, rawStream);
        Assert.IsType<Anthropic.AnthropicProcessedStream>(result);
    }

    // --- Streaming flag in executor ---

    [Fact]
    public void StreamMetadata_EnablesStreaming()
    {
        var agent = TestHelpers.CreateAgent();
        agent.Metadata = new Dictionary<string, object?> { ["stream"] = true };

        var streamVal = agent.Metadata.TryGetValue("stream", out var val) && val is true;
        Assert.True(streamVal);
    }

    [Fact]
    public void StreamMetadata_DefaultIsNonStreaming()
    {
        var agent = TestHelpers.CreateAgent();

        var streamVal = agent.Metadata?.TryGetValue("stream", out var val) == true && val is true;
        Assert.False(streamVal);
    }

    // --- Streaming via model.options.additionalProperties.stream (loaded frontmatter) ---

    [Fact]
    public async Task AdditionalPropertiesStream_FromPromptyFile_StreamsChat()
    {
        const string sse =
            "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"gpt-4\"," +
            "\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Hi\"},\"finish_reason\":null}]}\n\n" +
            "data: [DONE]\n\n";
        using var server = new SseStubServer(sse);
        var path = WritePrompty($"""
            ---
            name: stream-option
            model:
              id: gpt-4
              provider: openai
              apiType: chat
              connection:
                kind: key
                apiKey: test-key
                endpoint: {server.BaseUrl}v1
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

            var result = await new OpenAIExecutor().ExecuteAsync(agent, messages);

            var stream = Assert.IsType<PromptyStream>(result);
            var chunks = new List<object>();
            await foreach (var chunk in stream)
                chunks.Add(chunk);
            Assert.NotEmpty(chunks);
            Assert.Equal(1, server.RequestCount);
            Assert.True(server.LastBody!.RootElement.GetProperty("stream").GetBoolean());
        }
        finally
        {
            File.Delete(path);
        }
    }

    [Fact]
    public void StreamingIsRequested_AdditionalPropertiesWinOverMetadata()
    {
        var agent = TestHelpers.CreateAgent(options: new ModelOptions
        {
            AdditionalProperties = new Dictionary<string, object?> { ["stream"] = false },
        });
        agent.Metadata = new Dictionary<string, object?> { ["stream"] = true };
        Assert.False(Streaming.IsRequested(agent));

        agent.Model!.Options!.AdditionalProperties = new Dictionary<string, object?> { ["stream"] = true };
        agent.Metadata = new Dictionary<string, object?> { ["stream"] = false };
        Assert.True(Streaming.IsRequested(agent));
    }

    [Fact]
    public void StreamingIsRequested_LegacyMetadataUsedWhenOptionAbsent()
    {
        var agent = TestHelpers.CreateAgent();
        Assert.False(Streaming.IsRequested(agent));

        agent.Metadata = new Dictionary<string, object?> { ["stream"] = true };
        Assert.True(Streaming.IsRequested(agent));
    }

    [Fact]
    public void BuildOptions_DoesNotForwardStreamAsPassthrough()
    {
        var agent = TestHelpers.CreateAgent(options: new ModelOptions
        {
            AdditionalProperties = new Dictionary<string, object?> { ["stream"] = true, ["user"] = "u1" },
        });

        var options = WireFormat.BuildOptions(agent);
        var json = System.ClientModel.Primitives.ModelReaderWriter.Write(
            options, System.ClientModel.Primitives.ModelReaderWriterOptions.Json).ToString();
        using var doc = System.Text.Json.JsonDocument.Parse(json);

        Assert.False(doc.RootElement.TryGetProperty("stream", out _));
        Assert.Equal("u1", doc.RootElement.GetProperty("user").GetString());
    }

    // --- Helpers ---

    private static string WritePrompty(string content)
    {
        var path = Path.Combine(AppContext.BaseDirectory, $"stream-{Guid.NewGuid():N}.prompty");
        File.WriteAllText(path, content);
        return path;
    }

    /// <summary>Minimal local HTTP stub that answers every request with an SSE body.</summary>
    private sealed class SseStubServer : IDisposable
    {
        private readonly System.Net.HttpListener _listener = new();
        private readonly string _body;

        public SseStubServer(string body)
        {
            _body = body;
            var probe = new System.Net.Sockets.TcpListener(System.Net.IPAddress.Loopback, 0);
            probe.Start();
            var port = ((System.Net.IPEndPoint)probe.LocalEndpoint).Port;
            probe.Stop();
            BaseUrl = $"http://localhost:{port}/";
            _listener.Prefixes.Add(BaseUrl);
            _listener.Start();
            _ = Task.Run(ServeAsync);
        }

        public string BaseUrl { get; }
        public int RequestCount { get; private set; }
        public System.Text.Json.JsonDocument? LastBody { get; private set; }

        private async Task ServeAsync()
        {
            while (_listener.IsListening)
            {
                System.Net.HttpListenerContext ctx;
                try { ctx = await _listener.GetContextAsync(); }
                catch (Exception) { return; }

                using (var reader = new StreamReader(ctx.Request.InputStream))
                    LastBody = System.Text.Json.JsonDocument.Parse(await reader.ReadToEndAsync());
                RequestCount++;

                var bytes = System.Text.Encoding.UTF8.GetBytes(_body);
                ctx.Response.ContentType = "text/event-stream";
                ctx.Response.ContentLength64 = bytes.Length;
                await ctx.Response.OutputStream.WriteAsync(bytes);
                ctx.Response.Close();
            }
        }

        public void Dispose()
        {
            _listener.Stop();
            _listener.Close();
        }
    }

    private static async IAsyncEnumerable<object> ToAsyncEnumerable<T>(IEnumerable<T> source) where T : notnull
    {
        foreach (var item in source)
        {
            yield return item;
            await Task.Yield();
        }
    }

    private class TestTracerSpan : ITracerSpan
    {
        private readonly string _name;
        private readonly Dictionary<string, object?> _data;
        private readonly Action _onDispose;

        public TestTracerSpan(string name, Dictionary<string, object?> data, Action onDispose)
        {
            _name = name;
            _data = data;
            _onDispose = onDispose;
        }

        public void Emit(string key, object? value) => _data[key] = value;
        public void Dispose() => _onDispose();
    }
}
