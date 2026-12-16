import * as assert from "assert";
import * as fs from "fs";
import * as path from "path";
import { findLegacyProperties, legacyFormatHint } from "../../utils/legacyFormat";

suite("legacy (v1) frontmatter detection", () => {
	test("flags the v1 properties the v2 runtime cannot load", () => {
		const findings = findLegacyProperties({
			name: "legacy",
			version: "1.0",
			authors: ["a"],
			model: {
				api: "chat",
				configuration: { type: "azure_openai" },
				parameters: { max_tokens: 10 },
			},
			inputs: {
				question: { type: "string", sample: "hi" },
				lastName: "Doe",
			},
			template: "jinja2",
			sample: { question: "hi" },
		});
		assert.deepStrictEqual(findings.map(f => f.path).sort(), [
			"authors",
			"inputs.question.sample",
			"inputs.question.type",
			"model.api",
			"model.configuration",
			"model.parameters",
			"sample",
			"template",
			"version",
		]);
		assert.match(legacyFormatHint(findings), /model\.configuration → model\.connection/);
	});

	test("flags template.type", () => {
		assert.deepStrictEqual(findLegacyProperties({ template: { type: "jinja2" } }).map(f => f.path), ["template.type"]);
	});

	test("flags 2.0 beta inputSchema/outputSchema and properties wrappers", () => {
		assert.deepStrictEqual(findLegacyProperties({
			inputSchema: { properties: [] },
			outputSchema: { properties: [] },
			inputs: { properties: [{ name: "q", kind: "string" }] },
			outputs: { properties: { answer: { kind: "string" } } },
		}).map(f => f.path).sort(), ["inputSchema", "inputs.properties", "outputSchema", "outputs.properties"]);
		assert.deepStrictEqual(findLegacyProperties({ inputs: { properties: { kind: "object" } } }), []);
	});

	test("v2 frontmatter is clean", () => {
		assert.deepStrictEqual(findLegacyProperties({
			name: "basic",
			metadata: { authors: ["a"], version: "1" },
			model: { id: "gpt-4", provider: "openai", apiType: "chat", connection: { kind: "key" }, options: {} },
			inputs: { question: { kind: "string", default: "hi" } },
			template: { format: { kind: "jinja2" }, parser: { kind: "prompty" } },
		}), []);
		assert.deepStrictEqual(findLegacyProperties({ model: "gpt-4", inputs: [{ name: "q", kind: "string" }] }), []);
	});

	test("server copy stays in sync", () => {
		const packages = path.resolve(__dirname, "../../../..");
		const body = (file: string) => {
			const src = fs.readFileSync(file, "utf-8").replace(/\r\n/g, "\n");
			const start = src.indexOf("export interface LegacyFinding");
			const end = src.indexOf("export function legacyFormatHint");
			return src.slice(start, end < 0 ? undefined : end).trim();
		};
		assert.strictEqual(
			body(path.join(packages, "server", "src", "utils", "legacy-format.ts")),
			body(path.join(packages, "core", "src", "utils", "legacyFormat.ts")),
		);
	});
});
