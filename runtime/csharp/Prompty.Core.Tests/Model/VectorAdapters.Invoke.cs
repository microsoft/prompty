#nullable enable

using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using Prompty.Core;
using Prompty.OpenAI;

namespace Prompty.Core.Conformance;

public static partial class VectorAdapters
{
    // -----------------------------------------------------------------------
    // PromptConformance.invoke — real Pipeline.InvokeAsync against a stub server
    // -----------------------------------------------------------------------

    // Runs the real top-level invoke (prepare -> registered OpenAI executor ->
    // registered OpenAI processor). Only the network is replaced: the connection
    // endpoint points at an in-process HTTP listener that records the bytes sent.
    private static async Task<JsonNode?> PromptInvokeInvoke(JsonNode? inputNode, VectorContext ctx)
    {
        RegisterRealPromptInvokers();
        InvokerRegistry.RegisterExecutor("openai", new OpenAIExecutor());
        InvokerRegistry.RegisterProcessor("openai", new OpenAIProcessor());

        var input = inputNode as JsonObject ?? new JsonObject();
        var reply = Encoding.UTF8.GetBytes(input["response"]?.ToJsonString() ?? "{}");
        var port = FreeTcpPort();
        using var listener = new HttpListener();
        listener.Prefixes.Add($"http://localhost:{port}/");
        listener.Start();

        var captured = new List<(string Method, string Path, string Body)>();
        using var cts = new CancellationTokenSource();
        var serve = Task.Run(async () =>
        {
            while (!cts.IsCancellationRequested)
            {
                HttpListenerContext context;
                try
                {
                    context = await listener.GetContextAsync().ConfigureAwait(false);
                }
                catch (Exception) when (cts.IsCancellationRequested)
                {
                    return;
                }

                using (var reader = new StreamReader(context.Request.InputStream, Encoding.UTF8))
                {
                    var body = await reader.ReadToEndAsync().ConfigureAwait(false);
                    lock (captured)
                        captured.Add((context.Request.HttpMethod, context.Request.Url?.AbsolutePath ?? string.Empty, body));
                }
                context.Response.StatusCode = 200;
                context.Response.ContentType = "application/json";
                context.Response.ContentLength64 = reply.Length;
                await context.Response.OutputStream.WriteAsync(reply).ConfigureAwait(false);
                context.Response.Close();
            }
        });

        object result;
        try
        {
            var agentJson = input["agent"]?.DeepClone().AsObject() ?? new JsonObject();
            agentJson["model"]!["connection"]!["endpoint"] = $"http://localhost:{port}/v1";
            var data = ToObjectDictionary(agentJson);
            data["kind"] = "prompt";
            var agent = Agent.Load(data);
            var inputs = ToObjectDictionary(input["inputs"]?.AsObject() ?? new JsonObject());
            result = await Pipeline.InvokeAsync(agent, inputs).ConfigureAwait(false);
        }
        finally
        {
            cts.Cancel();
            listener.Stop();
            try { await serve.ConfigureAwait(false); } catch (ObjectDisposedException) { }
        }

        if (captured.Count != 1)
            throw new InvalidOperationException($"expected exactly one provider request, got {captured.Count}");
        var (method, path, requestBody) = captured[0];
        if (method != "POST" || path != "/v1/embeddings")
            throw new InvalidOperationException($"unexpected request {method} {path}");

        return new JsonObject
        {
            ["request"] = JsonNode.Parse(requestBody),
            ["result"] = JsonSerializer.SerializeToNode(result, result.GetType()),
        };
    }

    private static int FreeTcpPort()
    {
        var probe = new TcpListener(IPAddress.Loopback, 0);
        probe.Start();
        var port = ((IPEndPoint)probe.LocalEndpoint).Port;
        probe.Stop();
        return port;
    }
}
