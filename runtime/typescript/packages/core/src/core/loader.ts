/**
 * Prompty loader — loads .prompty files into typed Prompty objects.
 *
 * Splits frontmatter (YAML) from the markdown body, resolves
 * `${protocol:value}` references (env vars, file includes),
 * and delegates to `Prompty.load()`.
 *
 * @module
 */

import {
  closeSync,
  constants,
  existsSync,
  fstatSync,
  openSync,
  readFileSync,
  realpathSync,
} from "node:fs";
import { dirname, extname, isAbsolute, relative, resolve } from "node:path";
import matter from "gray-matter";
import { LoadContext, SaveContext } from "../model/context.js";
import { Agent } from "../model/agent.js";
import { PromptyLoadError } from "./errors.js";
import { checkConnectionTrust } from "./endpoint-trust.js";

export interface LoadOptions {
  /**
   * Additional directories that `${file:...}` references may read from.
   * The prompt file's directory is always allowed.
   */
  allowedFileRoots?: string[];
  /**
   * Additional origins trusted to receive ambient credentials (spec §2.5.1),
   * on top of the built-in provider origins and `PROMPTY_TRUSTED_ENDPOINTS`.
   * Entries are origins such as `http://localhost:11434` or
   * `https://*.contoso.com`; `*` trusts every endpoint.
   */
  trustedEndpoints?: string[];
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/**
 * Load a `.prompty` file and return a typed `Prompty`.
 *
 * @param path - File system path to a `.prompty` file.
 * @param options - Optional load behavior, including additional allowed file roots.
 * @returns Fully typed Prompty definition.
 */
export function load(path: string, options: LoadOptions = {}): Agent {
  const resolved = resolve(path);
  let raw: string;
  try {
    raw = readFileSync(resolved, "utf-8");
  } catch (err) {
    if ((err as { code?: string })?.code === "ENOENT") {
      throw new PromptyLoadError(
        "file_not_found",
        `Prompty file not found: ${resolved}`,
      );
    }
    throw err;
  }
  return buildAgent(raw, resolved, options);
}

/**
 * Return a `SaveContext` that strips internal `__`-prefixed metadata keys.
 *
 * This is the save-side counterpart to the `LoadContext` used during
 * {@link load}. Pass it to `agent.save()`, `agent.toYaml()`, or
 * `agent.toJson()` to keep serialised output clean.
 */
export function defaultSaveContext(
  overrides?: Partial<Pick<SaveContext, "collectionFormat" | "useShorthand">>,
): SaveContext {
  return new SaveContext({
    postSave: (data: Record<string, unknown>) => {
      const meta = data["metadata"];
      if (meta && typeof meta === "object" && !Array.isArray(meta)) {
        const cleaned: Record<string, unknown> = {};
        let hasKeys = false;
        for (const [k, v] of Object.entries(meta as Record<string, unknown>)) {
          if (!k.startsWith("__")) {
            cleaned[k] = v;
            hasKeys = true;
          }
        }
        if (hasKeys) {
          data["metadata"] = cleaned;
        } else {
          delete data["metadata"];
        }
      }
      return data;
    },
    ...overrides,
  });
}

// ---------------------------------------------------------------------------
// Internal pipeline
// ---------------------------------------------------------------------------

function buildAgent(
  raw: string,
  filePath: string,
  options: LoadOptions,
): Agent {
  // 1. Split frontmatter + body
  let data: Record<string, unknown> | undefined;
  let content: string;
  try {
    ({ data, content } = matter(raw, {
      engines: {
        js: { parse: rejectExecutableFrontmatter },
        javascript: { parse: rejectExecutableFrontmatter },
      },
    }) as unknown as {
      data: Record<string, unknown> | undefined;
      content: string;
    });
  } catch (err) {
    if (err instanceof PromptyLoadError) throw err;
    throw new PromptyLoadError(
      "invalid_frontmatter",
      `Invalid frontmatter: ${(err as Error)?.message ?? String(err)}`,
    );
  }

  // If there's a body (instructions), merge it in
  const frontmatter: Record<string, unknown> = data ?? {};
  if (content.trim()) {
    frontmatter.instructions = content.trim();
  }

  // v2 requires `template` to be an object ({format, parser}); a bare string
  // (e.g. legacy `template: jinja2`) is invalid. A `${...}` reference is left
  // for preProcess to resolve.
  const tmpl = frontmatter.template;
  if (typeof tmpl === "string" && !tmpl.startsWith("${")) {
    throw new PromptyLoadError(
      "invalid_template",
      `Invalid template format: ${JSON.stringify(tmpl)} (expected an object with format/parser)`,
    );
  }

  // Endpoint trust (spec §2.5.1) runs on the RAW connection, before references resolve.
  // File-backed model/connection content is inlined so Agent.load consumes the checked snapshot.
  const { agentDir, allowedRoots } = fileRoots(filePath, options);
  checkConnectionTrust(
    inlineRawConnection(frontmatter, agentDir, allowedRoots),
    options.trustedEndpoints,
  );

  // 2. Load via Prompty.load() with preProcess for ${protocol:value} expansion
  const ctx = new LoadContext({
    preProcess: makePreProcess(agentDir, allowedRoots) as (
      data: Record<string, unknown>,
    ) => Record<string, unknown>,
  });
  const agent = Agent.load(frontmatter, ctx);

  // Store source path so ${file:} references can resolve relative lookups.
  if (!agent.metadata) {
    agent.metadata = {};
  }
  agent.metadata["__source_path"] = filePath;

  return agent;
}

function fileRoots(
  agentFile: string,
  options: LoadOptions,
): { agentDir: string; allowedRoots: string[] } {
  const agentDir = realpathSync(dirname(agentFile));
  const allowedRoots = [
    agentDir,
    ...(options.allowedFileRoots ?? []).map((root) =>
      canonicalizeExistingPath(resolve(root)),
    ),
  ];
  return { agentDir, allowedRoots };
}

/** Return the path of a whole-value `${file:...}` reference, else undefined. */
function fileReferenceTarget(value: unknown, trim = false): string | undefined {
  if (typeof value !== "string") return undefined;
  const v = trim ? value.trim() : value;
  if (!v.startsWith("${") || !v.endsWith("}")) return undefined;
  const inner = v.slice(2, -1);
  const colon = inner.indexOf(":");
  if (colon === -1 || inner.slice(0, colon).toLowerCase() !== "file") {
    return undefined;
  }
  return inner.slice(colon + 1);
}

/**
 * Return the unresolved `model.connection` after inlining whole-value `${file:}`
 * references for `model` and `model.connection` (with the same containment as
 * reference resolution). Each referenced file is read exactly once and its
 * parsed content replaces the reference in `data`, so the trust check and
 * `Agent.load` see the same value.
 */
function inlineRawConnection(
  data: Record<string, unknown>,
  agentDir: string,
  allowedRoots: string[],
): unknown {
  const follow = (value: unknown, key: string): unknown => {
    const reference = fileReferenceTarget(value);
    if (reference === undefined) return value;
    const content = loadFileContent(
      resolveFileReference(agentDir, reference, allowedRoots, key),
    );
    if (fileReferenceTarget(content, true) !== undefined) {
      throw new PromptyLoadError(
        "file_reference",
        `File reference '${reference}' for key '${key}' must not itself be a \${file:...} reference`,
      );
    }
    return content;
  };

  if (!("model" in data)) return undefined;
  const model = follow(data["model"], "model");
  data["model"] = model;
  if (typeof model !== "object" || model === null || Array.isArray(model)) {
    return undefined;
  }
  const record = model as Record<string, unknown>;
  if (!("connection" in record)) return undefined;
  const connection = follow(record["connection"], "connection");
  record["connection"] = connection;
  return connection;
}
function rejectExecutableFrontmatter(): never {
  throw new Error("JavaScript frontmatter is not supported in .prompty files");
}

// ---------------------------------------------------------------------------
// Reference resolution via preProcess
// ---------------------------------------------------------------------------

/**
 * Return a `preProcess` callback that resolves `${protocol:value}`
 * references in every dict the loader visits.
 *
 * Supported protocols:
 * - `${env:VAR_NAME}` — environment variable (required)
 * - `${env:VAR_NAME:default}` — environment variable with default
 * - `${file:relative/path}` — load file content (JSON/YAML/text)
 *
 * File references are limited to the prompt directory by default. Callers may
 * provide additional allowed roots via `allowedFileRoots`.
 */
function makePreProcess(
  agentDir: string,
  allowedRoots: string[],
): (data: unknown) => unknown {
  return (data: unknown): unknown => {
    if (typeof data !== "object" || data === null || Array.isArray(data)) {
      return data;
    }

    const record = data as Record<string, unknown>;
    for (const [key, value] of Object.entries(record)) {
      if (
        typeof value !== "string" ||
        !value.startsWith("${") ||
        !value.endsWith("}")
      ) {
        continue;
      }

      const inner = value.slice(2, -1);
      const colonIdx = inner.indexOf(":");
      if (colonIdx === -1) continue;

      const protocol = inner.slice(0, colonIdx).toLowerCase();
      const val = inner.slice(colonIdx + 1);

      if (protocol === "env") {
        // Support ${env:VAR:default}
        const nextColon = val.indexOf(":");
        const varName = nextColon === -1 ? val : val.slice(0, nextColon);
        const defaultVal =
          nextColon === -1 ? undefined : val.slice(nextColon + 1);

        const envVal = process.env[varName];
        if (envVal !== undefined) {
          record[key] = envVal;
        } else if (defaultVal !== undefined) {
          record[key] = defaultVal;
        } else {
          throw new PromptyLoadError(
            "env_var_not_set",
            `Environment variable '${varName}' not set for key '${key}'`,
          );
        }
      } else if (protocol === "file") {
        const filePath = resolveFileReference(agentDir, val, allowedRoots, key);
        record[key] = loadFileContent(filePath);
      }
    }

    return record;
  };
}

function resolveFileReference(
  agentDir: string,
  reference: string,
  allowedRoots: string[],
  key: string,
): string {
  const candidate = isAbsolute(reference)
    ? resolve(reference)
    : resolve(agentDir, reference);
  if (!isWithinAnyRoot(candidate, allowedRoots)) {
    throw new PromptyLoadError(
      "file_reference",
      `File reference '${reference}' resolves outside allowed roots for key '${key}'. Allowed roots: ${allowedRoots.join(", ")}`,
    );
  }
  if (!existsSync(candidate)) {
    throw new PromptyLoadError(
      "file_reference",
      `Referenced file '${reference}' not found for key '${key}' (resolved to ${candidate})`,
    );
  }

  const resolved = realpathSync(candidate);
  if (!isWithinAnyRoot(resolved, allowedRoots)) {
    throw new PromptyLoadError(
      "file_reference",
      `File reference '${reference}' resolves outside allowed roots for key '${key}'. Allowed roots: ${allowedRoots.join(", ")}`,
    );
  }
  return resolved;
}

function isWithinAnyRoot(path: string, roots: string[]): boolean {
  return roots.some((root) => {
    const rel = relative(root, path);
    return rel === "" || (!rel.startsWith("..") && !isAbsolute(rel));
  });
}

function canonicalizeExistingPath(path: string): string {
  return existsSync(path) ? realpathSync(path) : resolve(path);
}

/**
 * Read a regular file, rejecting FIFOs, devices and sockets. The file is opened
 * non-blocking and its type is checked on the opened descriptor, so the type
 * cannot change between the check and the read.
 */
function readRegularFile(path: string): string {
  const fd = openSync(path, constants.O_RDONLY | (constants.O_NONBLOCK ?? 0));
  try {
    if (!fstatSync(fd).isFile()) {
      throw new PromptyLoadError(
        "file_reference",
        `Referenced path '${path}' is not a regular file`,
      );
    }
    return readFileSync(fd, "utf-8");
  } finally {
    closeSync(fd);
  }
}

function loadFileContent(path: string): unknown {
  const raw = readRegularFile(path);
  const ext = extname(path).toLowerCase();

  if (ext === ".json") {
    return JSON.parse(raw);
  }
  // For YAML we return raw string — the loader handles YAML natively
  return raw;
}
