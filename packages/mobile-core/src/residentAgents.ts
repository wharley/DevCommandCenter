/**
 * The resident agents as the desktop serves them to the phone
 * (`GET /api/v1/mobile/agents`): each one that talks, with its mascot, how
 * it is, its own conversation to open and its latest news. Like the
 * attention snapshot, a phone that sends back the `snapshotId` it holds gets
 * `{ unchanged, snapshotId }` while nothing changed.
 *
 * The mascot is drawn by `clayMascot.ts`, the desktop's own clay body.
 */

/** Projects of the agents' own conversations; they are not tasks. */
export const AGENT_HOME_PREFIX = "dcc-agent-";

export function isAgentHome(projectId: string | null | undefined): boolean {
	return !!projectId && projectId.startsWith(AGENT_HOME_PREFIX) && projectId.length > AGENT_HOME_PREFIX.length;
}

export type ResidentAgentState = "needsYou" | "working" | "watching" | "asleep";

export type ResidentAgentAvatar = {
	color: string;
	arms: number;
	eyes: string;
	/** `octopus` | `drop` | `block` | `ghost` | `cat` | `cloud` */
	shape: string;
	/** `none` | `glasses` | `magnifier` | `antenna` | `cap` */
	accessory: string;
};

export type ResidentAgent = {
	id: string;
	name: string;
	preset: string | null;
	avatar: ResidentAgentAvatar;
	state: ResidentAgentState;
	/** Its own conversation, once it has one (started on the desktop). */
	conversationSessionId: string | null;
	/**
	 * What it does now, from desktops that tell it: the task it runs (and
	 * when the turn started), or whether its own conversation is answering.
	 */
	now: { task: string | null; startedAt: string | null; replying: boolean } | null;
	/** The Coordinator's last answer, short, for the home; null for the others. */
	said: { text: string; at: string | null } | null;
	/** Its latest finished turn, anywhere. */
	last: { sessionId: string; title: string | null; at: string; inConversation: boolean } | null;
};

export type ResidentAgentsSnapshot =
	| { unchanged: true; snapshotId: string }
	| { unchanged: false; snapshotId: string | null; agents: ResidentAgent[] };

const STATES: ResidentAgentState[] = ["needsYou", "working", "watching", "asleep"];

function text(value: unknown): string | null {
	return typeof value === "string" && value.length > 0 ? value : null;
}

function parseAgent(raw: unknown): ResidentAgent | null {
	if (!raw || typeof raw !== "object") return null;
	const value = raw as Record<string, unknown>;
	const id = text(value.id);
	const name = text(value.name);
	if (!id || !name) return null;
	const avatar = (value.avatar ?? {}) as Record<string, unknown>;
	const state = STATES.includes(value.state as ResidentAgentState) ? (value.state as ResidentAgentState) : "asleep";
	const last = value.last as Record<string, unknown> | null | undefined;
	const lastSession = last ? text(last.sessionId) : null;
	const lastAt = last ? text(last.at) : null;
	const now = value.now as Record<string, unknown> | null | undefined;
	const said = value.said as Record<string, unknown> | null | undefined;
	const saidText = said ? text(said.text) : null;
	return {
		id,
		name,
		preset: text(value.preset),
		avatar: {
			color: text(avatar.color) ?? "blue",
			arms: typeof avatar.arms === "number" ? avatar.arms : 3,
			eyes: text(avatar.eyes) ?? "round",
			shape: text(avatar.shape) ?? "octopus",
			accessory: text(avatar.accessory) ?? "none",
		},
		state,
		conversationSessionId: text(value.conversationSessionId),
		now:
			now && typeof now === "object"
				? { task: text(now.task), startedAt: text(now.startedAt), replying: now.replying === true }
				: null,
		said: said && saidText ? { text: saidText, at: text(said.at) } : null,
		last:
			last && lastSession && lastAt
				? { sessionId: lastSession, title: text(last.title), at: lastAt, inConversation: last.inConversation === true }
				: null,
	};
}

/** The route's answer; `unchanged` only counts when it answers `after`. */
export function parseResidentAgents(data: unknown, after: string | null): ResidentAgentsSnapshot | null {
	if (!data || typeof data !== "object") return null;
	const value = data as Record<string, unknown>;
	const snapshotId = text(value.snapshotId);
	if (value.unchanged === true) {
		return snapshotId && snapshotId === after ? { unchanged: true, snapshotId } : null;
	}
	if (!Array.isArray(value.agents)) return null;
	return {
		unchanged: false,
		snapshotId,
		agents: value.agents.flatMap((raw) => {
			const agent = parseAgent(raw);
			return agent ? [agent] : [];
		}),
	};
}

/** `agents.mood.*` / `agents.state.*` on the desktop. */
export function residentStateLabel(state: ResidentAgentState): string {
	switch (state) {
		case "needsYou":
			return "Precisa de você";
		case "working":
			return "Trabalhando";
		case "watching":
			return "De olho";
		case "asleep":
			return "Dormindo";
	}
}

/** "há 5 min" — the latest news, short. */
export function relativeTime(at: string, now: number): string {
	const then = Date.parse(at);
	if (Number.isNaN(then)) return "";
	const minutes = Math.max(0, Math.round((now - then) / 60_000));
	if (minutes < 1) return "agora";
	if (minutes < 60) return `há ${minutes} min`;
	const hours = Math.round(minutes / 60);
	if (hours < 24) return `há ${hours} h`;
	const days = Math.round(hours / 24);
	return days === 1 ? "ontem" : `há ${days} dias`;
}

/** The card's second line: what it last did, or how to start talking. */
export function residentNews(agent: ResidentAgent, now: number): string {
	if (agent.last) {
		const when = relativeTime(agent.last.at, now);
		const what = agent.last.inConversation ? "Respondeu na conversa" : `Terminou ${agent.last.title ?? "uma tarefa"}`;
		return when ? `${what} · ${when}` : what;
	}
	return agent.conversationSessionId ? "Conversa aberta" : "Comece a conversa no Mac";
}
