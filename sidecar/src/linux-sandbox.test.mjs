import assert from "node:assert/strict";
import test from "node:test";

import { runnableSandbox } from "./linux-sandbox.mjs";

const sandbox = { enabled: true, filesystem: { allowWrite: ["/task"] } };

test("the sandbox is left as it is where Claude can run it whole", () => {
	assert.deepEqual(
		runnableSandbox(sandbox, { restricted: false, ports: [], exists: () => false }),
		sandbox,
	);
});

test("under Ubuntu's restriction the socket folders are hidden instead of filtered", () => {
	const made = runnableSandbox(sandbox, {
		restricted: true,
		ports: [],
		env: { SSH_AUTH_SOCK: "/tmp/ssh-abc/agent.1" },
		exists: (folder) => ["/run", "/tmp/ssh-abc"].includes(folder),
	});
	assert.equal(made.network.allowAllUnixSockets, true);
	assert.deepEqual(made.filesystem, {
		allowWrite: ["/task"],
		denyRead: ["/run", "/tmp/ssh-abc"],
	});
	assert.equal(made.enabled, true);
});

test("a key agent loose in /tmp never hides /tmp", () => {
	const made = runnableSandbox(sandbox, {
		restricted: true,
		ports: [],
		env: { SSH_AUTH_SOCK: "/tmp/agent.sock" },
		exists: () => true,
	});
	assert.ok(!made.filesystem.denyRead.includes("/tmp"));
});
