import * as path from "path";
import Mocha from "mocha";

export function run(): Promise<void> {
	const mocha = new Mocha({ ui: "tdd", color: true, timeout: 120_000 });
	mocha.addFile(path.join(__dirname, "extension.smoke.js"));
	return new Promise((resolve, reject) => {
		mocha.run((failures) => (failures > 0 ? reject(new Error(`${failures} smoke test(s) failed`)) : resolve()));
	});
}
