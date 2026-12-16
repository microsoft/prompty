import * as http from "http";
import type { AddressInfo } from "net";

export interface RecordedRequest {
	method: string;
	url: string;
	authorization: string | undefined;
	body: Record<string, unknown>;
}

/** A local OpenAI-compatible Chat Completions endpoint that returns canned replies. */
export class FakeOpenAI {
	readonly requests: RecordedRequest[] = [];
	private server = http.createServer((req, res) => void this.handle(req, res));

	constructor(
		private readonly reply: (body: Record<string, unknown>) => string,
		private readonly streamChunks: (body: Record<string, unknown>) => string[],
	) {}

	async start(): Promise<string> {
		await new Promise<void>((resolve) => this.server.listen(0, "127.0.0.1", resolve));
		const { port } = this.server.address() as AddressInfo;
		return `http://127.0.0.1:${port}/v1`;
	}

	stop(): Promise<void> {
		return new Promise((resolve) => this.server.close(() => resolve()));
	}

	private async handle(req: http.IncomingMessage, res: http.ServerResponse): Promise<void> {
		let raw = "";
		for await (const chunk of req) {
			raw += chunk;
		}
		let body: Record<string, unknown> = {};
		try {
			body = raw ? JSON.parse(raw) : {};
		} catch {
			// Recorded as an empty body.
		}
		this.requests.push({ method: req.method ?? "", url: req.url ?? "", authorization: req.headers.authorization, body });

		if (req.method !== "POST" || !req.url?.endsWith("/chat/completions")) {
			res.writeHead(404, { "content-type": "application/json" });
			res.end(JSON.stringify({ error: { message: `unexpected ${req.method} ${req.url}` } }));
			return;
		}

		const base = { id: "chatcmpl-smoke", created: Math.floor(Date.now() / 1000), model: String(body.model ?? "") };
		if (body.stream === true) {
			res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache" });
			const send = (data: unknown) => res.write(`data: ${JSON.stringify(data)}\n\n`);
			for (const [i, content] of this.streamChunks(body).entries()) {
				send({
					...base,
					object: "chat.completion.chunk",
					choices: [{ index: 0, delta: i === 0 ? { role: "assistant", content } : { content }, finish_reason: null }],
				});
			}
			send({ ...base, object: "chat.completion.chunk", choices: [{ index: 0, delta: {}, finish_reason: "stop" }] });
			res.end("data: [DONE]\n\n");
			return;
		}

		res.writeHead(200, { "content-type": "application/json" });
		res.end(
			JSON.stringify({
				...base,
				object: "chat.completion",
				choices: [{ index: 0, message: { role: "assistant", content: this.reply(body) }, finish_reason: "stop" }],
				usage: { prompt_tokens: 5, completion_tokens: 3, total_tokens: 8 },
			}),
		);
	}
}
