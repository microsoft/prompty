# Releasing Prompty

This document describes how to publish new versions of the Prompty runtimes.

## Overview

Both runtimes use **tag-based releases**: push a GPG-signed tag, CI builds/tests/publishes
via OIDC (no secrets needed).

| Runtime | Registry | Tag format | CI workflow |
|---------|----------|------------|-------------|
| Python | [PyPI](https://pypi.org/project/prompty/) | `python/{version}` | `prompty-python.yml` |
| TypeScript | [npm](https://www.npmjs.com/package/@prompty/core) | `typescript/{version}` | `prompty-ts-release.yml` |

Those tags are produced with **release-please**, run **locally by a maintainer**
(see below). The manual tag-and-push steps later in this document remain as a
break-glass path.

## Automated releases (release-please, maintainer-run)

Prompty ships **seven runtimes independently** via
[release-please](https://github.com/googleapis/release-please). There is no shared
version number — `python/2.1.0` and `rust/2.0.3` can coexist. Config lives in
`release-please-config.json` + `.release-please-manifest.json` at the repo root.

> **Why not a CI workflow?** The `microsoft` org blocks the Actions `GITHUB_TOKEN`
> from creating pull requests, and a tag cut by `GITHUB_TOKEN` does **not** trigger
> the tag-listening publish workflows. So there is no `release-please.yml` — a
> maintainer runs the release-please **CLI locally under their own `gh` identity**.
> The org permits real users to open PRs and push tags, so this needs **no GitHub
> App, no PAT, and no org-owner approval**. A tag pushed by a real user *does*
> trigger the publish workflow.

> **VS Code extension** (`vscode/`) is intentionally **not** managed by
> release-please. It keeps its own tag-driven pipeline; see
> [VS Code extension](#vs-code-extension).

### Flow

```
conventional commit on main
        │
        ▼
maintainer runs `release-please release-pr`   ── opens/updates one "Release PR"
        │   (locally, as themselves)              per runtime with changes
        ▼                                          (title: "chore(<runtime>): release <ver>")
merge the Release PR  ── bumps version files, writes CHANGELOG
        │
        ▼
maintainer runs `release-please github-release` ── pushes a tag like `python/2.1.0`
        │                                              + creates the GitHub Release
        ▼
prompty-<runtime>.yml ── existing publish workflow triggers on the tag and publishes
```

release-please **only opens PRs and cuts tags**; nothing publishes until a human
merges a Release PR *and* runs `github-release`. Commits route to a runtime by the
**paths they touch**; add a scope when ambiguous (`feat(python):`, `fix(rust):`).
Only `feat`, `fix`, `perf`, `revert`, `deps` trigger releases; `feat!:` /
`BREAKING CHANGE:` bumps major.

### Components

| Component  | Path                               | release-type | Version source                                       | Publish |
| ---------- | ---------------------------------- | ------------ | ---------------------------------------------------- | ------- |
| `python`   | `runtime/python/prompty`           | `python`     | `prompty/_version.py` (`# x-release-please-version`) | ✅ PyPI  |
| `rust`     | `runtime/rust`                     | `rust`       | all workspace `Cargo.toml` (native)                  | ✅ crates|
| `typescript` | `runtime/typescript/packages/core` | `node`     | all `packages/*/package.json` (`node-workspace`)     | ✅ npm   |
| `csharp`   | `runtime/csharp`                   | `simple`     | 4 `*.csproj` `<Version>` (annotated)                 | ✅ NuGet |
| `java`     | `runtime/java`                     | `simple`     | `build.gradle.kts` `version` (annotated)             | check only |
| `go`       | `runtime/go/prompty`               | `go`         | git tag only                                         | check only |
| `swift`    | `runtime/swift/prompty`            | `simple`     | git tag only                                         | check only |

Tag format (`tag-separator:"/"`, `include-component-in-tag:true`, `include-v-in-tag:false`)
reproduces the existing `python/2.1.0` tags exactly — **no publish workflow changed**.

### Graduating beta → 2.0.0

All runtimes were on `2.0.0-beta.N`. The manifest is seeded at each runtime's last
beta with **no prerelease mode**, so the first Release PR graduates each runtime to a
clean **`2.0.0`** stable release; normal `2.0.1` / `2.1.0` / `3.0.0` bumps follow.

### Running a release (maintainer CLI)

Run from a clone where `gh auth status` shows **you** authenticated with `repo` +
`workflow` scopes. The `$(gh auth token)` below passes your identity to the CLI.

> **CRITICAL — tag separator.** The publish workflows trigger on slash tags
> (`python/2.*`), so the release **must** be tagged `python/2.0.0`, not the
> release-please default `python-2.0.0` (hyphen). Two things control this, and
> **both** are required:
>
> 1. `release-please-config.json` sets **`"tag-separator": "/"`**. This is the real
>    knob. The schema field is `tag-separator`; a top-level `separator` key is
>    **silently ignored** (root `additionalProperties` drops it), leaving the
>    separator `undefined` → default `-`. This exact typo shipped once and produced
>    `python-2.0.0` / `python-2.0.1` despite the flags below. Verify with
>    `release-please debug-config … | grep tagSeparator` — it must print `'/'`, not
>    `undefined`.
> 2. Always pass `--config-file` **and** `--manifest-file`. Without them
>    release-please never loads `release-please-config.json` at all and falls back
>    to every default (including the `-` separator).

```bash
# 1. Open / update the Release PR (safe to re-run; add --dry-run to preview)
npx --yes release-please@16 release-pr \
  --token="$(gh auth token)" --repo-url=microsoft/prompty --target-branch=main \
  --config-file=release-please-config.json \
  --manifest-file=.release-please-manifest.json

# 2. Merge the Release PR on GitHub (all publish checks must be green).

# 3. Cut the tag + GitHub Release, which triggers the publish workflow
npx --yes release-please@16 github-release \
  --token="$(gh auth token)" --repo-url=microsoft/prompty --target-branch=main \
  --config-file=release-please-config.json \
  --manifest-file=.release-please-manifest.json
```

If `github-release` ever produces the wrong tag, remediate deterministically:

```bash
# delete the bad release + tag, recreate the correct one at the merge commit
gh release delete "python-2.0.0" --repo microsoft/prompty --yes --cleanup-tag
gh release create "python/2.0.0" --repo microsoft/prompty \
  --target <merge-commit-sha> --title "python/2.0.0" --notes-file notes.md
```

A tag pushed this way (by you) triggers `prompty-python.yml` → PyPI publish via OIDC.

### Verify on the first Release PR (before merging)

- **typescript** — confirm all four `packages/*/package.json` versions **and** their
  `^@prompty/core` ranges bump (`node-workspace`); if a sibling is missed, register it
  as its own package in the config.
- **rust** — confirm all workspace members + `path`/`version` deps bump together.
- **csharp / java** — confirm the annotated `<Version>` / `version =` lines rewrite.
- **python** — Release PR sets `_version.py` to `2.0.0`; the built wheel is `prompty-2.0.0`.

## Pre-flight checklist (MUST DO before every release)

Run these **exact** steps locally before pushing tags. They mirror CI.
If these pass locally, CI will pass. **Do not skip this.**

### Repo hygiene pre-flight

Enable the local hook once per clone so staged files are normalized through
`.gitattributes` and whitespace errors are blocked before commit:

```bash
git config core.hooksPath .githooks
```

Before releasing, confirm the repository has no whitespace errors or tracked
CRLF files:

```bash
git diff --check
git ls-files --eol | grep 'w/crlf'  # should print nothing
```

### TypeScript pre-flight

```bash
cd runtime/typescript

# 1. Clean install from lockfile (exactly like CI)
rm -rf node_modules packages/*/node_modules packages/*/dist
# Windows: Remove-Item -Recurse -Force node_modules -EA 0; Get-ChildItem packages -Dir | % { Remove-Item -Recurse -Force "$_\node_modules","$_\dist" -EA 0 }

npm ci

# 2. Build all packages INCLUDING DTS declarations
npm run build

# 3. Run all tests
npm run test

# 4. Type-check
npm run lint
```

> **Why clean build matters**: `tsup` generates TypeScript declarations (DTS) using a
> stricter compiler mode than Vitest. Code can pass tests but fail DTS build. Always
> build from clean before tagging.

### Python pre-flight

```bash
cd runtime/python/prompty

# 1. Lint
uv run ruff check .

# 2. Format check
uv run ruff format --check .

# 3. Run tests with coverage (exact CI command)
python -m pytest tests/ -q --tb=short --cov=prompty --cov-report=term --cov-report=json
# Windows venv: .venv\Scripts\python.exe -m pytest ...
```

## Release steps

### 1. Bump versions

**Python** — edit `runtime/python/prompty/prompty/_version.py`:
```python
VERSION = "2.0.0a4"  # PEP 440: a=alpha, b=beta, rc=release candidate
```

**TypeScript** — update all 4 packages + cross-references:
```bash
cd runtime/typescript
node -e "
const fs = require('fs');
const version = '2.0.0-alpha.4';  // <-- set your version here
for (const p of ['core','openai','foundry','anthropic']) {
  const path = 'packages/' + p + '/package.json';
  const pkg = JSON.parse(fs.readFileSync(path, 'utf8'));
  const old = pkg.version;
  pkg.version = version;
  for (const depType of ['dependencies','devDependencies','peerDependencies']) {
    if (!pkg[depType]) continue;
    for (const [k,v] of Object.entries(pkg[depType])) {
      if (k.startsWith('@prompty/') && v.includes(old)) {
        pkg[depType][k] = v.replace(old, version);
      }
    }
  }
  fs.writeFileSync(path, JSON.stringify(pkg, null, 2) + '\n');
  console.log(p + ': ' + pkg.version);
}
"
```

### 2. Run pre-flight checks

See [Pre-flight checklist](#pre-flight-checklist-must-do-before-every-release) above.

### 3. Commit (GPG-signed)

```bash
git add -A
git commit -S -m "chore: bump versions to {version}"

# Verify signature
git log --format="%h %G? %s" -1  # must show 'G'
```

### 4. Push

```bash
git push origin main
```

### 5. Tag (GPG-signed) and push

```bash
git tag -s "python/2.0.0a4" -m "Prompty Python 2.0.0a4

<release notes>"

git tag -s "typescript/2.0.0-alpha.4" -m "Prompty TypeScript 2.0.0-alpha.4

<release notes>"

git push origin "python/2.0.0a4" "typescript/2.0.0-alpha.4"
```

### 6. Monitor CI

https://github.com/microsoft/prompty/actions

### 7. Verify published packages

```bash
# Python
pip install prompty==2.0.0a4
python -c "import prompty; print(prompty.__version__)"

# TypeScript
npm info @prompty/core versions --json | tail -5
```

## CI environment details

### TypeScript

| Workflow | Node | OS | Purpose |
|----------|------|----|---------|
| `prompty-ts-check.yml` | 22, 24 | ubuntu, windows | Test matrix |
| `prompty-ts-release.yml` | 24 | ubuntu | Publish (npm 11+ for OIDC) |

### Python

| Workflow | Python | OS | Purpose |
|----------|--------|----|---------|
| `prompty-python-check.yml` | 3.11, 3.12, 3.13 | ubuntu | Test matrix |
| `prompty-python-check.yml` | 3.11 | windows | Compat check |
| `prompty-python.yml` | 3.11 | ubuntu | Publish to PyPI |

## Packages published

### Python (single package with extras)

| Install | What you get |
|---------|-------------|
| `pip install prompty` | Core only |
| `pip install prompty[openai]` | + OpenAI provider |
| `pip install prompty[foundry]` | + Microsoft Foundry provider |
| `pip install prompty[anthropic]` | + Anthropic provider |
| `pip install prompty[jinja2]` | + Jinja2 renderer |
| `pip install prompty[all]` | Everything |

### TypeScript (separate packages)

| Package | What it is |
|---------|-----------|
| `@prompty/core` | Loader, pipeline, types, tracing |
| `@prompty/openai` | OpenAI provider |
| `@prompty/foundry` | Microsoft Foundry provider |
| `@prompty/anthropic` | Anthropic provider |

## VS Code extension

The extension (`vscode/prompty`, Marketplace id `ms-toolsai.prompty`) is built by
[`.github/workflows/prompty-vscode.yml`](.github/workflows/prompty-vscode.yml). It
consumes the published `@prompty/*` npm packages pinned by
`vscode/prompty/packages/core/package-lock.json`, so the VSIX build doesn't depend on
building `runtime/typescript`. GitHub only builds the VSIX. Signing and Marketplace
publishing happen in the internal Azure DevOps pipeline
`devdiv/DevDiv/PromptyExtensionPublish`.

### Versions and channels

The Marketplace only accepts numeric `X.Y.Z` versions, and every upload (stable or
pre-release) needs a version that hasn't been used before. Following the VS Code
convention, use even minors for stable releases (`2.2.x`, `2.4.x`) and odd minors for
pre-releases (`2.3.x`).

| Trigger | Channel | Version |
|---------|---------|---------|
| Push tag `vscode/X.Y.Z` | stable | `X.Y.Z`; must equal `vscode/prompty/package.json` `version` or the run fails |
| Push tag `vscode/X.Y.Z-pre` | pre-release (`vsce --pre-release`) | `X.Y.Z` |
| Push tag `vscode/X.Y.Z-signtest.N` | stable packaging, **sign test only, never published** | `X.Y.Z`; must equal `package.json` `version` |
| `workflow_dispatch` | stable unless `pre_release: true` | `version` input, else `package.json` |
| Pull request touching `vscode/prompty/**` | validation only | `package.json` |

Any other `vscode/*` tag (for example `vscode/2.2.0-rc.1`) fails the run.

### Artifact contract (consumed by ADO)

- Release runs (tag or `workflow_dispatch`) upload exactly one artifact named
  **`prompty-vsix`**, containing a single file:
  `prompty-<version>-<channel>-<yyyymmdd.hhmmss>.vsix`, where `<channel>` is `release`
  or `prerelease`.
- Pull request runs upload `prompty-vsix-pr` instead, so they can never be used as a
  release source.
- The run summary records the version, channel, VSIX name, SHA-256, and commit.
- Before upload, the workflow checks that the VSIX contains the core, server, and trace
  bundles. It also checks that the VSIX contains no terminal command execution
  (`createTerminal(`, `.sendText(`, `prompty --source`; MSRC 150092 regression) and
  that the manifest's pre-release flag matches the requested channel.
- An extension-host smoke test (`npm run test:smoke`, under `xvfb-run`) installs that
  exact VSIX into a clean VS Code. It checks activation, language-server diagnostics and
  completions, preview, and a streaming and non-streaming run against a local fake
  OpenAI endpoint, including a file name full of shell metacharacters. No terminal may
  open. It uses no secrets or live endpoints.

### GitHub Release (consumed by ADO)

Tag pushes also create a GitHub Release for the tag, with that same single
`prompty-<version>-<channel>-<yyyymmdd.hhmmss>.vsix` attached as the only asset.
The separate `release` job does this after `build` (lint, packaging, unit tests,
VSIX checks, and the smoke test) passes. It's the only job with `contents: write`;
the rest of the workflow is `contents: read`. Pull request and `workflow_dispatch`
runs never create releases.

| Tag | GitHub Release | Title | Notes |
|-----|----------------|-------|-------|
| `vscode/X.Y.Z` | release (not marked "latest") | `Prompty VS Code extension X.Y.Z` | `## X.Y.Z` section of `vscode/prompty/CHANGELOG.md` |
| `vscode/X.Y.Z-pre` | prerelease | `Prompty VS Code extension X.Y.Z (pre-release)` | same |
| `vscode/X.Y.Z-signtest.N` | prerelease | `SIGN TEST, not for Marketplace` | warning only |

If a release for the tag already exists, the job fails instead of adding a second
VSIX. Delete the release (`gh release delete <tag> -R microsoft/prompty`) before
re-running.

The ADO pipeline downloads the asset with `DownloadGitHubRelease@0` over a GitHub
service connection (release tag `vscode/...`, itemPattern `*.vsix`). It then
ESRP-signs the single `*.vsix` and publishes it. It passes `--pre-release` to
`vsce publish` ONLY when the file name contains `-prerelease-` (equivalently, the
manifest has `Microsoft.VisualStudio.Code.PreRelease=true`). The `prompty-vsix`
Actions artifact is unchanged, and `gh run download <runId> -R microsoft/prompty -n
prompty-vsix` still works as a fallback.

### Cutting a stable release

```bash
# 1. Bump vscode/prompty/package.json "version" (and package-lock.json), update
#    vscode/prompty/CHANGELOG.md, and merge via PR.
# 2. Tag the merge commit and push.
git tag -s vscode/2.2.0 -m "vscode/2.2.0"
git push origin vscode/2.2.0
# 3. Wait for "prompty VSCode Extension build" to pass and create the GitHub Release
#    vscode/2.2.0, then queue PromptyExtensionPublish for that release tag.
```

For a pre-release, push `vscode/X.Y.Z-pre` (odd minor), or run the workflow manually
with `pre_release: true` and an unused `version`. A manual run only produces the
`prompty-vsix` artifact, not a GitHub Release.

### Sign test

To check ESRP signing without publishing, tag the commit to test with
`vscode/X.Y.Z-signtest.N`, where `X.Y.Z` is the `package.json` version. The VSIX is
built exactly like the stable `X.Y.Z` build (no suffix in `package.json` or the
manifest), and the GitHub prerelease is titled "SIGN TEST, not for Marketplace". Sign
it in ADO with test codesigning, never publish it, then clean up:

```bash
git tag vscode/2.2.0-signtest.1 <commit>
git push origin vscode/2.2.0-signtest.1
# ... run PromptyExtensionPublish with codesign=test against that release ...
gh release delete vscode/2.2.0-signtest.1 -R microsoft/prompty --cleanup-tag --yes
git tag -d vscode/2.2.0-signtest.1
```

### Local build

```bash
cd vscode/prompty
npm ci                      # postinstall runs `npm ci` in packages/core, trace, server
npm run lint && npm run test:unit
npm run generate-grammar
npx vsce package --no-dependencies --allow-missing-repository   # runs vscode:prepublish
npm run test:smoke          # installs the single *.vsix (or $PROMPTY_VSIX) into a clean VS Code
```

## Troubleshooting

### OIDC publish fails with 403

The trusted publisher config on the registry must match exactly:
- **Owner**: `microsoft`
- **Repository**: `prompty`
- **Workflow filename**: `prompty-python.yml` or `prompty-ts-release.yml`
- **Environment**: *(leave blank)*

### DTS build fails but tests pass

`tsup` DTS is stricter than Vitest. Common fix: `as unknown as Record<string, unknown>`.
**Always run `npm run build` from clean before tagging.**

### npm self-upgrade fails (`Cannot find module 'promise-retry'`)

Known Node 22 bug ([npm/cli#9151](https://github.com/npm/cli/issues/9151)).
Publish workflow uses Node 24 which ships npm 11 natively. Do NOT add
`npm install -g npm@latest` to any workflow.

### Python line continuation fails on Windows CI

PowerShell doesn't support `\` line continuation. Keep `run:` commands on a single line.

### Re-tagging after a failed publish

```bash
# Delete old tags
git tag -d "typescript/2.0.0-alpha.4"
git push origin :refs/tags/typescript/2.0.0-alpha.4

# Fix, commit, push
git push origin main

# Re-tag and push
git tag -s "typescript/2.0.0-alpha.4" -m "..."
git push origin "typescript/2.0.0-alpha.4"
```

> **PyPI does not allow re-uploading the same version.** If Python published but TS
> failed, only re-tag TS. If you must re-publish Python, bump to the next version.
