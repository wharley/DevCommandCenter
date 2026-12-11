/**
 * The team as the desktop's column shows it (`apps/native/src/data/agent_line.rs`
 * and `team_order.rs`): the "now" line under each name, picked by priority,
 * and the order — the Coordinator on top, then who needs the person, then
 * the rest by how much is going on with them.
 */

import type { ResidentAgent, ResidentAgentState } from "./residentAgents.ts";

/** The coordinator's preset (`dcc_core::domain::agent_guide::GUIDE_PRESET`). */
export const COORDINATOR_PRESET = "guide";
/** The house reviewer's preset. */
export const REVIEWER_PRESET = "reviewer";

export function isCoordinator(agent: Pick<ResidentAgent, "preset">): boolean {
	return agent.preset === COORDINATOR_PRESET;
}

/** The Coordinator is always there for a request: still, never asleep under its moon. */
export function coordinatorState(state: ResidentAgentState): ResidentAgentState {
	return state === "asleep" ? "watching" : state;
}

/** `urgent` reads amber, `active` green, `quiet` gray. */
export type TeamLineTone = "urgent" | "active" | "quiet";

/** "12 min", "1 h 5 min", or nothing under a minute (the desktop's `elapsed`). */
export function elapsedLabel(startedAt: string | null, now: number): string {
	if (!startedAt) return "";
	const started = Date.parse(startedAt);
	if (Number.isNaN(started)) return "";
	const minutes = Math.floor(Math.max(0, now - started) / 60_000);
	if (minutes === 0) return "";
	if (minutes < 60) return `${minutes} min`;
	return `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

/**
 * `agents.team.line.*`: what the agent does now and how it reads; `time`
 * goes at the row's end, as the phone mockup has it ("agora", "2 min").
 */
export function teamLine(agent: ResidentAgent, now: number): { text: string; tone: TeamLineTone; time: string } {
	if (agent.state === "needsYou") return { text: "Precisa de você", tone: "urgent", time: "agora" };
	const task = agent.now?.task;
	if (task) return { text: task, tone: "active", time: elapsedLabel(agent.now?.startedAt ?? null, now) };
	if (agent.now?.replying) return { text: "Respondendo…", tone: "active", time: "" };
	// A desktop that doesn't say what it does still says it works.
	if (agent.state === "working") return { text: "Trabalhando", tone: "active", time: "" };
	if (agent.state === "watching") return { text: "De olho nos gatilhos", tone: "quiet", time: "" };
	return { text: "Disponível", tone: "quiet", time: "" };
}

export type TeamPlace = "coordinator" | "needsYou" | "team";

const RANK: Record<ResidentAgentState, number> = { working: 0, watching: 1, asleep: 2, needsYou: 3 };
const GROUP: Record<TeamPlace, number> = { coordinator: 0, needsYou: 1, team: 2 };

/** The team in the column's order, each with its place. */
export function arrangeTeam(agents: ResidentAgent[]): { agent: ResidentAgent; place: TeamPlace }[] {
	return agents
		.map((agent, index) => {
			const place: TeamPlace = isCoordinator(agent) ? "coordinator" : agent.state === "needsYou" ? "needsYou" : "team";
			return { agent, place, index };
		})
		.sort((a, b) => GROUP[a.place] - GROUP[b.place] || RANK[a.agent.state] - RANK[b.agent.state] || a.index - b.index)
		.map(({ agent, place }) => ({ agent, place }));
}

/**
 * Only what comes ready (the Coordinator and the house Reviewer): the team
 * still has no one of its own, so the empty card shows.
 */
export function teamIsOnlyTheHouse(agents: ResidentAgent[]): boolean {
	return agents.every((agent) => agent.preset === COORDINATOR_PRESET || agent.preset === REVIEWER_PRESET);
}
