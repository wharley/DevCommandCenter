import { existsSync, readdirSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const doors = () => join(homedir(), ".dcc", "always-on-doors");

/**
 * The ports this machine keeps on for its tasks and that answer now: the
 * tunnels and services the person turned on in DCC. The DCC server keeps a
 * socket named after each (`always_on/door.rs`).
 */
export function keptPorts(dir = doors()) {
	try {
		return readdirSync(dir)
			.filter((name) => /^\d+$/.test(name))
			.map(Number)
			.sort((a, b) => a - b);
	} catch {
		return [];
	}
}

/**
 * The sandbox reaching those ports and nothing else of this machine's. On
 * macOS Claude Code takes the list; on Linux it has no setting for it, and
 * `alwaysOnEnv` brings them in. The keys the tunnels use stay out of reach
 * of the commands: the tunnel is what a task needs.
 */
export function withKeptPorts(sandbox, { ports, platform, exists = existsSync }) {
	const keys = join(homedir(), ".dcc", "always-on");
	const made = { ...sandbox };
	if (exists(keys)) {
		made.filesystem = {
			...sandbox.filesystem,
			denyRead: [...(sandbox.filesystem?.denyRead ?? []), keys],
		};
	}
	if (platform === "darwin" && ports.length > 0) {
		made.network = { ...sandbox.network, allowLocalPorts: ports };
	}
	return made;
}

/** Claude Code runs this file before each command, in the command's shell. */
export function alwaysOnEnv({ exists = existsSync, dir = doors() } = {}) {
	const script = join(dir, "open.sh");
	return exists(script) ? { CLAUDE_ENV_FILE: script } : {};
}
