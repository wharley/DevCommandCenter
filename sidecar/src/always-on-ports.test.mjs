import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { alwaysOnEnv, keptPorts, withKeptPorts } from "./always-on-ports.mjs";
import { runnableSandbox } from "./linux-sandbox.mjs";

const keys = join(homedir(), ".dcc", "always-on");
const sandbox = { enabled: true, filesystem: { allowWrite: ["/task"] } };

test("the ports are the doors the server opened", () => {
	const dir = mkdtempSync(join(tmpdir(), "dcc-doors-"));
	try {
		assert.deepEqual(keptPorts(join(dir, "none")), []);
		assert.deepEqual(alwaysOnEnv({ dir }), {});
		for (const name of ["open.sh", "5544", "443"]) writeFileSync(join(dir, name), "");
		assert.deepEqual(keptPorts(dir), [443, 5544]);
		assert.deepEqual(alwaysOnEnv({ dir }), { CLAUDE_ENV_FILE: join(dir, "open.sh") });
	} finally {
		rmSync(dir, { recursive: true });
	}
});

test("a Mac opens only those ports, and the keys are never read", () => {
	const made = withKeptPorts(sandbox, {
		ports: [5544],
		platform: "darwin",
		exists: () => true,
	});
	assert.deepEqual(made.network, { allowLocalPorts: [5544] });
	assert.deepEqual(made.filesystem, { allowWrite: ["/task"], denyRead: [keys] });
});

test("on Linux the doors need the socket filter off, as under Ubuntu", () => {
	const at = (ports) =>
		runnableSandbox(sandbox, {
			restricted: false,
			env: {},
			platform: "linux",
			ports,
			exists: (path) => path === "/run" || path === keys,
		});
	assert.equal(at([]).network, undefined);
	assert.equal(at([5544]).network.allowAllUnixSockets, true);
	assert.deepEqual(at([5544]).filesystem.denyRead, [keys, "/run"]);
});
