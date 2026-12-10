import * as assert from "assert";
import * as fs from "fs";
import * as path from "path";
import * as vscode from "vscode";
import { FakeOpenAI } from "./fakeOpenAI";

const EXTENSION_ID = "ms-toolsai.prompty";
const WORKSPACE = requireEnv("PROMPTY_SMOKE_WORKSPACE");
const EXTENSIONS_DIR = requireEnv("PROMPTY_SMOKE_EXTENSIONS_DIR");
const SENTINEL = requireEnv("PROMPTY_SMOKE_SENTINEL");
const RUNS_DIR = path.join(WORKSPACE, ".runs");
const STREAM_CHUNKS = ["Hello", " from", " the", " stream"];

function requireEnv(name: string): string {
	const value = process.env[name];
	if (!value) {
		throw new Error(`${name} is not set; run the smoke suite through runSmoke.js`);
	}
	return value;
}

async function waitFor<T>(what: string, probe: () => T | undefined | Promise<T | undefined>, timeoutMs = 30_000): Promise<T> {
	const deadline = Date.now() + timeoutMs;
	for (;;) {
		const value = await probe();
		if (value !== undefined) {
			return value;
		}
		if (Date.now() > deadline) {
			throw new Error(`Timed out waiting for ${what}`);
		}
		await new Promise((r) => setTimeout(r, 250));
	}
}

function chatPrompty(modelId: string, endpoint: string, stream: boolean): string {
	return [
		"---",
		`name: ${modelId}`,
		"model:",
		`  id: ${modelId}`,
		"  provider: openai",
		"  apiType: chat",
		"  connection:",
		"    kind: key",
		`    endpoint: ${endpoint}`,
		"    apiKey: smoke-test-key",
		...(stream ? ["  options:", "    additionalProperties:", "      stream: true"] : []),
		"inputs:",
		"  - name: question",
		"    kind: string",
		"    default: Say hello",
		"---",
		"system:",
		"You are a smoke test.",
		"",
		"user:",
		"{{question}}",
		"",
	].join("\n");
}

function samePath(a: string, b: string): boolean {
	const norm = (p: string) => (process.platform === "win32" ? path.resolve(p).toLowerCase() : path.resolve(p));
	return norm(a) === norm(b);
}

function writeFixture(name: string, content: string): vscode.Uri {
	const file = path.join(WORKSPACE, name);
	fs.writeFileSync(file, content, "utf-8");
	return vscode.Uri.file(file);
}

function listTraces(): Set<string> {
	return new Set(fs.existsSync(RUNS_DIR) ? fs.readdirSync(RUNS_DIR).filter((f) => f.endsWith(".tracy")) : []);
}

/** Run a prompt through the extension command and return the top-level result recorded in its new trace. */
async function runPrompt(uri: vscode.Uri): Promise<{ result: unknown; tracePath: string }> {
	const before = listTraces();
	await vscode.commands.executeCommand("prompty.runPrompt", uri);
	const created = [...listTraces()].filter((f) => !before.has(f));
	assert.strictEqual(created.length, 1, `expected one new trace in ${RUNS_DIR}, got ${created.join(", ") || "none"}`);
	const tracePath = path.join(RUNS_DIR, created[0]);
	const trace = JSON.parse(fs.readFileSync(tracePath, "utf-8")) as { trace?: { result?: unknown } };
	assert.ok(trace.trace, `trace ${tracePath} has no root span`);
	return { result: trace.trace.result, tracePath };
}

suite("Prompty extension smoke (installed VSIX)", () => {
	const server = new FakeOpenAI(
		(body) => `SMOKE-REPLY:${String(body.model)}`,
		() => STREAM_CHUNKS,
	);
	let endpoint = "";
	const openedTerminals: string[] = [];
	const disposables: vscode.Disposable[] = [];

	suiteSetup(async () => {
		disposables.push(vscode.window.onDidOpenTerminal((t) => openedTerminals.push(t.name)));
		endpoint = await server.start();
	});

	suiteTeardown(async () => {
		disposables.forEach((d) => d.dispose());
		await server.stop();
	});

	teardown(() => {
		assert.deepStrictEqual(openedTerminals, [], "the extension must never open a terminal");
		assert.strictEqual(vscode.window.terminals.length, 0, "no terminals may exist");
	});

	test("activates from the installed VSIX when a .prompty file opens", async () => {
		const ext = vscode.extensions.getExtension(EXTENSION_ID);
		assert.ok(ext, `${EXTENSION_ID} is not installed`);
		const installedFrom = path.relative(fs.realpathSync(EXTENSIONS_DIR), fs.realpathSync(ext.extensionPath));
		assert.ok(!installedFrom.startsWith("..") && !path.isAbsolute(installedFrom), `extension loaded from ${ext.extensionPath}, not the VSIX install`);

		const uri = writeFixture("smoke-activate.prompty", chatPrompty("gpt-smoke-activate", endpoint, false));
		await vscode.window.showTextDocument(await vscode.workspace.openTextDocument(uri));
		await waitFor("extension activation", () => (ext.isActive ? true : undefined));
	});

	test("language server reports diagnostics", async () => {
		const uri = writeFixture(
			"smoke-diagnostics.prompty",
			["---", "name: smoke-diagnostics", "model:", "  id: gpt-smoke", "  provider: bogus", "---", "system:", "Hi.", ""].join("\n"),
		);
		await vscode.window.showTextDocument(await vscode.workspace.openTextDocument(uri));
		const diagnostic = await waitFor("an 'Unknown provider' diagnostic", () =>
			vscode.languages.getDiagnostics(uri).find((d) => d.message.includes("Unknown provider 'bogus'")),
		);
		assert.strictEqual(diagnostic.range.start.line, 4);
	});

	test("language server validates frontmatter against the Prompty schema", async () => {
		const sample = vscode.Uri.file(path.join(WORKSPACE, "test-sample.prompty"));
		await vscode.window.showTextDocument(await vscode.workspace.openTextDocument(sample));
		const valid = writeFixture("smoke-schema-valid.prompty", chatPrompty("gpt-smoke-schema", endpoint, false));
		await vscode.window.showTextDocument(await vscode.workspace.openTextDocument(valid));
		const invalid = writeFixture(
			"smoke-schema-invalid.prompty",
			["---", "name: smoke-schema", "model:", "  id: gpt-smoke", "  options:", "    temperature: hot", "---", "system:", "Hi.", ""].join("\n"),
		);
		await vscode.window.showTextDocument(await vscode.workspace.openTextDocument(invalid));
		const diagnostic = await waitFor("a schema diagnostic on temperature", () =>
			vscode.languages.getDiagnostics(invalid).find((d) => String(d.source).includes("yaml-schema") && d.range.start.line === 5),
		);
		assert.ok(diagnostic, "schema validation should flag a non-numeric temperature");
		// Documents validate in open order, so the earlier files have settled by now.
		const validSchemaDiags = [sample, valid].flatMap((u) =>
			vscode.languages.getDiagnostics(u)
				.filter((d) => String(d.source).includes("yaml-schema") || d.message.startsWith("Legacy Prompty property"))
				.map((d) => `${path.basename(u.fsPath)}:${d.range.start.line}: ${d.message}`),
		);
		assert.deepStrictEqual(validSchemaDiags, [], "valid v2 files should have no schema or legacy diagnostics");
	});

	test("language server warns about Prompty v1 frontmatter", async () => {
		const uri = writeFixture(
			"smoke-v1.prompty",
			[
				"---",
				"name: smoke-v1",
				"model:",
				"  api: chat",
				"  configuration:",
				"    type: azure_openai",
				"  parameters:",
				"    max_tokens: 10",
				"---",
				"system:",
				"Hi.",
				"",
			].join("\n"),
		);
		await vscode.window.showTextDocument(await vscode.workspace.openTextDocument(uri));
		const diagnostic = await waitFor("a v1 'model.configuration' warning", () =>
			vscode.languages.getDiagnostics(uri).find((d) => d.message.includes("Legacy Prompty property 'model.configuration'")),
		);
		assert.strictEqual(diagnostic.range.start.line, 4);
		assert.strictEqual(diagnostic.severity, vscode.DiagnosticSeverity.Warning);
	});

	test("language server returns completions", async () => {
		const uri = writeFixture(
			"smoke-completion.prompty",
			["---", "name: smoke-completion", "model:", "  id: gpt-smoke", "  provider: ", "---", "system:", "Hi.", ""].join("\n"),
		);
		const doc = await vscode.workspace.openTextDocument(uri);
		await vscode.window.showTextDocument(doc);
		const position = new vscode.Position(4, "  provider: ".length);
		const labels = await waitFor("provider completions", async () => {
			const list = await vscode.commands.executeCommand<vscode.CompletionList>("vscode.executeCompletionItemProvider", uri, position);
			const names = list.items.map((i) => (typeof i.label === "string" ? i.label : i.label.label));
			return names.includes("openai") ? names : undefined;
		});
		assert.ok(labels.includes("anthropic"), `completions: ${labels.join(", ")}`);
	});

	test("runs a prompt against a local OpenAI-compatible endpoint", async () => {
		const uri = writeFixture("smoke-chat.prompty", chatPrompty("gpt-smoke-chat", endpoint, false));
		const before = server.requests.length;
		const { result, tracePath } = await runPrompt(uri);

		const request = server.requests[before];
		assert.ok(request, "the fake endpoint received no request");
		assert.strictEqual(request.url, "/v1/chat/completions");
		assert.strictEqual(request.authorization, "Bearer smoke-test-key");
		assert.strictEqual(request.body.model, "gpt-smoke-chat");
		assert.strictEqual(result, "SMOKE-REPLY:gpt-smoke-chat");

		const tabs = () => vscode.window.tabGroups.all.flatMap((g) => g.tabs);
		try {
			await waitFor(
				"the trace viewer tab",
				() =>
					tabs().find(
						(t) => t.input instanceof vscode.TabInputCustom && t.input.viewType === "prompty.traceViewer" && samePath(t.input.uri.fsPath, tracePath),
					),
				10_000,
			);
		} catch (err) {
			const open = tabs().map((t) => `${t.label} [${(t.input as { viewType?: string })?.viewType ?? (t.input as object)?.constructor?.name}]`);
			throw new Error(`${(err as Error).message}; open tabs: ${open.join(", ")}`, { cause: err });
		}
	});

	test("streams a prompt response", async () => {
		const uri = writeFixture("smoke-stream.prompty", chatPrompty("gpt-smoke-stream", endpoint, true));
		const before = server.requests.length;
		const { result } = await runPrompt(uri);
		assert.strictEqual(server.requests[before]?.body.stream, true, "request was not sent with stream: true");
		assert.strictEqual(result, STREAM_CHUNKS.join(""));
	});

	test("runs a prompt whose file name contains shell metacharacters without a shell (MSRC 150092)", async () => {
		// v1 ran `prompty --source <file>` in a terminal; this name would have executed `touch` there.
		const name = "smoke; touch $PROMPTY_SMOKE_SENTINEL; $(touch $PROMPTY_SMOKE_SENTINEL) `touch $PROMPTY_SMOKE_SENTINEL`.prompty";
		const uri = writeFixture(name, chatPrompty("gpt-smoke-injection", endpoint, false));
		const { result } = await runPrompt(uri);
		assert.strictEqual(result, "SMOKE-REPLY:gpt-smoke-injection");
		assert.ok(!fs.existsSync(SENTINEL), "a shell command embedded in the file name was executed");
	});

	test("runs the active prompt when the command has no URI (Command Palette)", async () => {
		const uri = writeFixture("smoke-palette.prompty", chatPrompty("gpt-smoke-palette", endpoint, false));
		await vscode.window.showTextDocument(await vscode.workspace.openTextDocument(uri));
		const before = listTraces();
		await vscode.commands.executeCommand("prompty.runPrompt");
		const created = [...listTraces()].filter((f) => !before.has(f));
		assert.strictEqual(created.length, 1, "running from the palette should run the active .prompty file");
	});

	test("opens the preview panel", async () => {
		const uri = writeFixture("smoke-preview.prompty", chatPrompty("gpt-smoke-preview", endpoint, false));
		await vscode.window.showTextDocument(await vscode.workspace.openTextDocument(uri));
		await vscode.commands.executeCommand("prompty.previewPrompt");
		const tab = await waitFor("the preview panel", () =>
			vscode.window.tabGroups.all
				.flatMap((g) => g.tabs)
				.find((t) => t.input instanceof vscode.TabInputWebview && t.input.viewType.includes("prompty.preview")),
		);
		assert.strictEqual(tab.label, "Preview: smoke-preview.prompty");
	});
});
