import { existsSync, readFileSync } from "node:fs";
import { homedir, userInfo } from "node:os";
import { dirname, join } from "node:path";

import { keptPorts, withKeptPorts } from "./always-on-ports.mjs";

const USERNS_RESTRICTION = "/proc/sys/kernel/apparmor_restrict_unprivileged_userns";

/**
 * Ubuntu (24.04 on) strips the user namespaces a program makes for itself.
 * Claude Code's sandbox needs a second one for its Unix-socket filter, so
 * every sandboxed command fails there with "apply-seccomp: write
 * /proc/self/setgroups … Permission denied" (anthropics/claude-code#101946).
 */
function usernsRestricted() {
	if (process.platform !== "linux") return false;
	try {
		return readFileSync(USERNS_RESTRICTION, "utf8").trim() === "1";
	} catch {
		return false;
	}
}

/**
 * Where programs outside the sandbox listen: the person's service manager
 * and D-Bus run commands for whoever asks, so do tmux and Docker, and the
 * key agents sign.
 */
function socketFolders(env) {
	const { uid } = userInfo();
	const home = homedir();
	return [
		"/run",
		"/tmp/.X11-unix",
		`/tmp/tmux-${uid}`,
		join(home, ".docker", "run"),
		join(home, ".docker", "desktop"),
		...(env.SSH_AUTH_SOCK ? [dirname(env.SSH_AUTH_SOCK)] : []),
	];
}

/**
 * The sandbox as this computer can run it. Where Ubuntu's restriction is on
 * the socket filter goes, and the folders its sockets live in are hidden
 * from the commands instead; writes and network stay limited as before.
 * Anywhere else it is left as it is, which is stricter.
 */
export function runnableSandbox(
	asked,
	{
		restricted = usernsRestricted(),
		env = process.env,
		exists = existsSync,
		ports = keptPorts(),
		platform = process.platform,
	} = {},
) {
	const sandbox = withKeptPorts(asked, { ports, platform, exists });
	// The ports kept on come in through sockets, which the filter would stop.
	if (!restricted && !(platform === "linux" && ports.length > 0)) return sandbox;
	// `/` or `/tmp` itself would hide the task along with the socket.
	const hidden = socketFolders(env).filter(
		(folder) => !["/", "/tmp", homedir()].includes(folder) && exists(folder),
	);
	return {
		...sandbox,
		network: { ...sandbox.network, allowAllUnixSockets: true },
		filesystem: {
			...sandbox.filesystem,
			denyRead: [...new Set([...(sandbox.filesystem?.denyRead ?? []), ...hidden])],
		},
	};
}
