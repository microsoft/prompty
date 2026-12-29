// Smoke check for the built @prompty/anthropic bundle.
//
// Usage: node dist-smoke.cjs <esm|cjs>
//
// Loads dist/index.js (ESM, via import) or dist/index.cjs (CJS, via require),
// then runs AnthropicExecutor on the key-based connection path so the real
// Anthropic SDK client is constructed and sends a request to a local stub.
// Prints the captured request as JSON on success.

const http = require("node:http");
const path = require("node:path");
const { pathToFileURL } = require("node:url");

async function main() {
  const mode = process.argv[2];
  const dist = path.resolve(__dirname, "..", "..", "dist");
  const isEsm = mode === "esm";
  const core = isEsm ? await import("@prompty/core") : require("@prompty/core");
  const pkg = isEsm
    ? await import(pathToFileURL(path.join(dist, "index.js")).href)
    : require(path.join(dist, "index.cjs"));

  let captured = null;
  const server = http.createServer((req, res) => {
    let raw = "";
    req.on("data", (chunk) => (raw += chunk));
    req.on("end", () => {
      captured = {
        method: req.method,
        url: req.url,
        apiKey: req.headers["x-api-key"] ?? String(req.headers.authorization ?? "").replace(/^Bearer /, ""),
        body: JSON.parse(raw),
      };
      res.writeHead(200, { "content-type": "application/json" });
      res.end(
        JSON.stringify({
          id: "msg_stub",
          type: "message",
          role: "assistant",
          model: "claude-stub",
          content: [{ type: "text", text: "stub reply" }],
          stop_reason: "end_turn",
          stop_sequence: null,
          usage: { input_tokens: 1, output_tokens: 1 },
        }),
      );
    });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();

  try {
    const agent = core.Agent.load({
      name: "dist-smoke",
      model: {
        id: "claude-stub",
        provider: "anthropic",
        apiType: "chat",
        connection: { kind: "key", apiKey: "sk-stub", endpoint: `http://127.0.0.1:${port}` },
      },
    });
    const messages = [new core.Message({ role: "user", parts: [{ kind: "text", value: "hi" }] })];
    const response = await new pkg.AnthropicExecutor().execute(agent, messages);
    process.stdout.write(JSON.stringify({ request: captured, responseId: response.id }));
  } finally {
    server.close();
  }
}

main().catch((err) => {
  process.stderr.write(String(err && err.stack ? err.stack : err));
  process.exit(1);
});
