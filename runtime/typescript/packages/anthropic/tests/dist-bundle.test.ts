/**
 * Built-bundle regression: the Anthropic SDK must load in both the ESM and
 * CJS builds when the executor constructs a key-based client.
 *
 * Runs in a child Node process (not vitest's module runner) so the real
 * ESM/CJS loader semantics apply. Requires `npm run build` first.
 */

import { describe, it, expect } from "vitest";
import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as path from "node:path";

const pkgDir = path.resolve(__dirname, "..");
const smoke = path.join(__dirname, "fixtures", "dist-smoke.cjs");

function runSmoke(mode: "esm" | "cjs") {
  const out = execFileSync(process.execPath, [smoke, mode], {
    cwd: pkgDir,
    encoding: "utf-8",
    timeout: 30_000,
  });
  return JSON.parse(out);
}

describe.each([
  ["esm", "index.js"],
  ["cjs", "index.cjs"],
] as const)("built %s bundle", (mode, file) => {
  it("constructs the Anthropic SDK client on the key-based path", () => {
    expect(
      fs.existsSync(path.join(pkgDir, "dist", file)),
      `dist/${file} missing — run "npm run build" first`,
    ).toBe(true);

    const result = runSmoke(mode);

    expect(result.responseId).toBe("msg_stub");
    expect(result.request.method).toBe("POST");
    expect(result.request.url).toBe("/v1/messages");
    expect(result.request.apiKey).toBe("sk-stub");
    expect(result.request.body.model).toBe("claude-stub");
  });
});
