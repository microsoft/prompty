/**
 * Extension-host smoke test launcher.
 *
 * Installs the packaged VSIX (not the source tree) into an isolated VS Code profile and
 * runs the smoke suite in that host. The VSIX is taken from PROMPTY_VSIX, or the single
 * *.vsix in the extension root.
 */
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import { downloadAndUnzipVSCode, runTests, runVSCodeCommand } from "@vscode/test-electron";

const EXTENSION_ROOT = path.resolve(__dirname, "../../../../..");
const EXTENSION_ID = "ms-toolsai.prompty";

function findVsix(): string {
	const fromEnv = process.env.PROMPTY_VSIX;
	if (fromEnv) {
		const resolved = path.resolve(fromEnv);
		if (!fs.existsSync(resolved)) {
			throw new Error(`PROMPTY_VSIX not found: ${resolved}`);
		}
		return resolved;
	}
	const candidates = fs.readdirSync(EXTENSION_ROOT).filter((f) => f.endsWith(".vsix"));
	if (candidates.length !== 1) {
		throw new Error(`Expected exactly one .vsix in ${EXTENSION_ROOT} (found ${candidates.length}); set PROMPTY_VSIX.`);
	}
	return path.join(EXTENSION_ROOT, candidates[0]);
}

async function main(): Promise<void> {
	const vsix = findVsix();
	const version = process.env.PROMPTY_SMOKE_VSCODE_VERSION ?? "stable";
	const cachePath = path.join(EXTENSION_ROOT, ".vscode-test");

	const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "prompty-smoke-"));
	const extensionsDir = path.join(tmp, "extensions");
	const userDataDir = path.join(tmp, "user-data");
	const workspaceDir = path.join(tmp, "workspace");
	// A manifest-only extension satisfies --extensionDevelopmentPath without loading the source tree.
	const devHostDir = path.join(tmp, "dev-host");
	for (const dir of [extensionsDir, userDataDir, workspaceDir, devHostDir]) {
		fs.mkdirSync(dir, { recursive: true });
	}
	fs.writeFileSync(
		path.join(devHostDir, "package.json"),
		JSON.stringify({ name: "prompty-smoke-host", publisher: "prompty-smoke", version: "0.0.0", engines: { vscode: "*" } }),
	);

	console.log(`[smoke] VSIX: ${vsix}`);
	console.log(`[smoke] Profile: ${tmp}`);
	fs.copyFileSync(path.join(EXTENSION_ROOT, "test-sample.prompty"), path.join(workspaceDir, "test-sample.prompty"));

	const vscodeExecutablePath = await downloadAndUnzipVSCode({ version, cachePath });
	const profileArgs = [`--extensions-dir=${extensionsDir}`, `--user-data-dir=${userDataDir}`];
	await runVSCodeCommand(["--install-extension", vsix, "--force", ...profileArgs], {
		version,
		cachePath,
		reuseMachineInstall: true,
	});

	const installed = fs.readdirSync(extensionsDir).filter((d) => d.toLowerCase().startsWith(`${EXTENSION_ID}-`));
	if (installed.length !== 1) {
		throw new Error(`VSIX did not install into ${extensionsDir} (found: ${fs.readdirSync(extensionsDir).join(", ")})`);
	}
	console.log(`[smoke] Installed: ${installed[0]}`);

	await runTests({
		vscodeExecutablePath,
		reuseMachineInstall: true,
		extensionDevelopmentPath: devHostDir,
		extensionTestsPath: path.join(__dirname, "suite", "index"),
		extensionTestsEnv: {
			PROMPTY_SMOKE_WORKSPACE: workspaceDir,
			PROMPTY_SMOKE_EXTENSIONS_DIR: extensionsDir,
			PROMPTY_SMOKE_SENTINEL: path.join(workspaceDir, "PWNED"),
		},
		launchArgs: [
			workspaceDir,
			...profileArgs,
			"--disable-workspace-trust",
			"--skip-welcome",
			"--skip-release-notes",
			"--disable-gpu",
		],
	});

	if (!process.env.PROMPTY_SMOKE_KEEP) {
		fs.rmSync(tmp, { recursive: true, force: true });
	}
}

main().catch((err: unknown) => {
	console.error("[smoke] Failed:", err);
	process.exit(1);
});
