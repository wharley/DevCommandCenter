import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import {
	DCC_AGENT_SESSION_ENV,
	DCC_PLUGIN_ID,
	DCC_SESSION_SETTINGS,
} from "./dcc-plugin.mjs";

test("a session DCC opens turns DCC's own plugin off", () => {
	assert.deepEqual(DCC_SESSION_SETTINGS, {
		enabledPlugins: { "dcc@devcommandcenter": false },
	});
	assert.deepEqual(DCC_AGENT_SESSION_ENV, { DCC_AGENT_SESSION: "1" });
});

test("the id is the one the repository's catalog installs", async () => {
	const root = new URL("../../", import.meta.url);
	const catalog = JSON.parse(
		await readFile(new URL(".claude-plugin/marketplace.json", root), "utf8"),
	);
	const plugin = catalog.plugins.find((entry) => entry.source === "./plugins/dcc");
	assert.equal(`${plugin.name}@${catalog.name}`, DCC_PLUGIN_ID);
});
