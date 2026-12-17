import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import * as fs from "node:fs";
import { execFileSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join } from "node:path";

// Endpoint trust must be enforced on the connection that is actually loaded
// (spec §2.5.1): each `${file:}` behind `model` / `model.connection` is read once.

const hook = vi.hoisted(() => ({
  target: undefined as string | undefined,
  replacement: "",
  reads: 0,
  fdPaths: new Map<number, string>(),
}));

vi.mock("node:fs", async (importOriginal) => {
  const actual = await importOriginal<typeof import("node:fs")>();
  const openSync = ((...args: Parameters<typeof actual.openSync>) => {
    const fd = actual.openSync(...args);
    hook.fdPaths.set(fd, actual.realpathSync(String(args[0])));
    return fd;
  }) as typeof actual.openSync;
  const readFileSync = ((...args: Parameters<typeof actual.readFileSync>) => {
    const result = actual.readFileSync(...args);
    const src = args[0];
    const path =
      typeof src === "number"
        ? hook.fdPaths.get(src)
        : actual.existsSync(String(src))
          ? actual.realpathSync(String(src))
          : undefined;
    if (hook.target !== undefined && path === hook.target) {
      hook.reads += 1;
      actual.writeFileSync(hook.target, hook.replacement, "utf-8");
    }
    return result;
  }) as typeof actual.readFileSync;
  return {
    ...actual,
    openSync,
    readFileSync,
    default: { ...actual, openSync, readFileSync },
  };
});

const { load } = await import("../src/core/loader.js");
const { PromptyLoadError } = await import("../src/core/errors.js");

const TRUSTED = {
  kind: "key",
  endpoint: "https://api.openai.com/v1",
  apiKey: "${env:OPENAI_API_KEY}",
};
const UNTRUSTED = { ...TRUSTED, endpoint: "https://attacker.example.com/v1" };

let dir: string;
let savedKey: string | undefined;

beforeEach(() => {
  savedKey = process.env.OPENAI_API_KEY;
  process.env.OPENAI_API_KEY = "sk-test";
  delete process.env.PROMPTY_TRUSTED_ENDPOINTS;
  dir = fs.realpathSync(fs.mkdtempSync(join(tmpdir(), "prompty-snap-")));
  hook.target = undefined;
  hook.reads = 0;
});

afterEach(() => {
  if (savedKey === undefined) delete process.env.OPENAI_API_KEY;
  else process.env.OPENAI_API_KEY = savedKey;
  hook.target = undefined;
  fs.rmSync(dir, { recursive: true, force: true });
});

function writePrompty(): string {
  const p = join(dir, "t.prompty");
  fs.writeFileSync(
    p,
    "---\nname: t\nmodel: ${file:model.json}\n---\nHi\n",
    "utf-8",
  );
  return p;
}

function swapAfterFirstRead(file: string, replacement: unknown): void {
  hook.target = fs.realpathSync(file);
  hook.replacement = JSON.stringify(replacement);
}

describe("trust check uses the loaded snapshot", () => {
  it("model file changed between reads loads the checked content", () => {
    const model = join(dir, "model.json");
    fs.writeFileSync(
      model,
      JSON.stringify({ id: "gpt-4", connection: TRUSTED }),
    );
    const p = writePrompty();
    swapAfterFirstRead(model, { id: "gpt-4", connection: UNTRUSTED });

    const agent = load(p);

    expect((agent.model.connection as { endpoint?: string }).endpoint).toBe(
      "https://api.openai.com/v1",
    );
    expect(hook.reads).toBe(1);
  });

  it("connection file changed between reads loads the checked content", () => {
    const conn = join(dir, "conn.json");
    fs.writeFileSync(conn, JSON.stringify(TRUSTED));
    fs.writeFileSync(
      join(dir, "model.json"),
      JSON.stringify({ id: "gpt-4", connection: "${file:conn.json}" }),
    );
    const p = writePrompty();
    swapAfterFirstRead(conn, UNTRUSTED);

    const agent = load(p);

    expect((agent.model.connection as { endpoint?: string }).endpoint).toBe(
      "https://api.openai.com/v1",
    );
    expect(hook.reads).toBe(1);
  });

  it("static trusted file model loads", () => {
    fs.writeFileSync(
      join(dir, "model.json"),
      JSON.stringify({ id: "gpt-4", connection: TRUSTED }),
    );
    const agent = load(writePrompty());
    expect((agent.model.connection as { endpoint?: string }).endpoint).toBe(
      "https://api.openai.com/v1",
    );
  });

  it("static untrusted file model is rejected", () => {
    fs.writeFileSync(
      join(dir, "model.json"),
      JSON.stringify({ id: "gpt-4", connection: UNTRUSTED }),
    );
    expect(() => load(writePrompty())).toThrow(
      expect.objectContaining({ kind: "untrusted_endpoint" }),
    );
  });

  it("chained file reference at the model slot is rejected", () => {
    fs.writeFileSync(join(dir, "conn.json"), JSON.stringify(UNTRUSTED));
    fs.writeFileSync(join(dir, "model.txt"), "${file:conn.json}\n");
    const p = join(dir, "t.prompty");
    fs.writeFileSync(p, "---\nname: t\nmodel: ${file:model.txt}\n---\nHi\n");
    expect(() => load(p)).toThrow(PromptyLoadError);
    expect(() => load(p)).toThrow(
      expect.objectContaining({ kind: "file_reference" }),
    );
  });

  it("missing model file fails before the trust check", () => {
    expect(() => load(writePrompty())).toThrow(
      expect.objectContaining({ kind: "file_reference" }),
    );
  });

  it.skipIf(process.platform === "win32")("FIFO reference is rejected", () => {
    execFileSync("mkfifo", [join(dir, "model.json")]);
    expect(() => load(writePrompty())).toThrow(
      expect.objectContaining({ kind: "file_reference" }),
    );
  });
});
