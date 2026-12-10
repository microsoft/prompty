# Changelog

## 2.2.0

First stable release of the Prompty 2 extension.

### Security

- Prompts run in-process through the Prompty TypeScript runtime. The extension never
  opens a terminal, sends text to a terminal, or spawns a process to run a prompt. This
  removes the v1 behavior that built a `prompty --source <file>` shell command from the
  file name (MSRC 150092). A unit test guards the source tree, and the release build
  checks the shipped VSIX.
- Updated dependencies with known vulnerabilities, including `@azure/msal-node` 7.2
  (via `@azure/identity` 4.14), `fast-xml-parser`, `fast-uri`, `glob`, `minimatch`,
  `cross-spawn`, `vite`, `terser`, `qs`, `serialize-javascript`, and `zod`.

### Changed

- Uses the GA Prompty TypeScript runtime: `@prompty/core`, `@prompty/openai`,
  `@prompty/foundry`, and `@prompty/anthropic` 2.1.0.
- Supports Prompty 2 `.prompty` files (`model`, `inputs`, `outputs`, `tools`,
  `template`). The 2.1.0 runtime doesn't load v1 or 2.0 beta frontmatter
  (`model.configuration`, `model.parameters`, `inputSchema`, `inputs.properties`, and
  similar). The editor now flags each legacy property with the Prompty 2 replacement,
  and a failed run explains what to change. Turn the warnings off with
  `prompty.showV1DeprecationWarnings`.
- `prompty.envFilePath` is now honored when running a prompt. Before, it was declared
  but ignored.
- `prompty.currentModelConfiguration` is marked deprecated. Neither v1 nor v2 used it.

### Fixed

- Schema validation, hover, and completions for frontmatter work again. The language
  server pointed at `Prompty.yaml`, which was renamed to `Agent.yaml`, so validation
  silently did nothing.
- `test-sample.prompty` uses the Prompty 2 shape.
- Running from the Command Palette or a keybinding runs the active `.prompty` file
  instead of failing with a TypeError. `View Trace` and `Refresh Models`, which need a
  tree item, no longer show in the Command Palette.
- A run with no connection and no API key now says to add a connection or set the key
  in a `.env` file, instead of only showing the SDK's "Missing credentials" error.
- Updated to `vscode-languageclient` / `vscode-languageserver` 10.
- Smaller VSIX that ships only the bundled extension, language server, and trace viewer.

### Removed

- Dropped the direct `@azure/ai-projects` dependency. Foundry support comes from
  `@prompty/foundry`.
