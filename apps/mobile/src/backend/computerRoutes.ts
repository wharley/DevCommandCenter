/**
 * Which computer a path of the API is about: the task a session, a workspace
 * or a request belongs to, the machine it names (`?machineId=`), or every
 * computer at once (the home's lists). The same routes the desktop forwards
 * to a task's machine (`http_api/machine_forward.rs`).
 */

export type Target =
	/** The desktop's own: the phone itself, its team's conversation, anything not below. */
	| { kind: "home" }
	/** By the id of a session, a workspace, a request or a proposal. */
	| { kind: "owner"; id: string }
	/** Named in the path; `path` without the name, as that machine is asked. */
	| { kind: "machine"; id: string; path: string }
	/** A machine's team or its conversation: that machine alone answers, never another in its place. */
	| { kind: "team"; id: string; path: string }
	/** A list with every computer's rows. */
	| { kind: "lists"; route: ListRoute }
	/** The same setting on any computer. */
	| { kind: "any" };

export type ListRoute = "attention" | "sessions" | "combs" | "catalog" | "agent-requests" | "task-proposals" | "agents";

const LISTS: Record<string, ListRoute> = {
	"/api/v1/mobile/attention": "attention",
	"/api/v1/sessions/search": "sessions",
	"/api/v1/combs": "combs",
	"/api/v1/mobile/catalog": "catalog",
	"/api/v1/mobile/agent-requests": "agent-requests",
	"/api/v1/mobile/task-proposals": "task-proposals",
	"/api/v1/mobile/agents": "agents",
};

const TEAM = /^\/api\/v1\/mobile\/(agents|room(\/.+)?)$/;

const OWNED = [
	/^\/api\/v1\/sessions\/([^/]+)\/.+$/,
	/^\/api\/v1\/mobile\/sessions\/([^/]+)\/.+$/,
	/^\/api\/v1\/mobile\/workspaces\/([^/]+)(?:\/.*)?$/,
	/^\/api\/v1\/mobile\/agent-requests\/([^/]+)\/respond$/,
	/^\/api\/v1\/mobile\/task-proposals\/([^/]+)\/[^/]+$/,
];

export function targetOf(method: string, path: string): Target {
	const [route = "", query = ""] = path.split("?");
	const params = new URLSearchParams(query);
	const machineId = params.get("machineId");
	if (machineId) {
		params.delete("machineId");
		const rest = params.toString();
		return { kind: TEAM.test(route) ? "team" : "machine", id: machineId, path: rest ? `${route}?${rest}` : route };
	}
	const list = method === "GET" ? LISTS[route] : undefined;
	if (list) return { kind: "lists", route: list };
	if (method === "GET" && route === "/api/v1/usage-limit/settings") return { kind: "any" };
	if (route === "/api/v1/events/stream") {
		const session = params.get("sessionId");
		return session ? { kind: "owner", id: session } : { kind: "home" };
	}
	for (const pattern of OWNED) {
		const id = pattern.exec(route)?.[1];
		if (id) return { kind: "owner", id: decodeURIComponent(id) };
	}
	return { kind: "home" };
}

/** `path` for a computer's own rows only, never those of the ones it follows. */
export function ownPath(path: string): string {
	return `${path}${path.includes("?") ? "&" : "?"}own=1`;
}

const OWNED_KEYS = ["sessionId", "workspaceId", "requestId", "parentSessionId", "childSessionId"];

/**
 * Reads the ids in an answer into `owners`: a row that names its machine is
 * that machine's, any other is `source`'s (null: the desktop's).
 */
export function learnOwners(owners: Map<string, string | null>, value: unknown, source: string | null): void {
	if (Array.isArray(value)) {
		for (const item of value) learnOwners(owners, item, source);
		return;
	}
	if (!value || typeof value !== "object") return;
	const row = value as Record<string, unknown>;
	const owner = typeof row.machineId === "string" ? row.machineId : source;
	for (const key of OWNED_KEYS) {
		if (typeof row[key] === "string") owners.set(row[key], owner);
	}
	if (Array.isArray(row.sessionIds)) {
		for (const id of row.sessionIds) if (typeof id === "string") owners.set(id, owner);
	}
	for (const nested of Object.values(row)) {
		if (nested && typeof nested === "object") learnOwners(owners, nested, owner);
	}
}
