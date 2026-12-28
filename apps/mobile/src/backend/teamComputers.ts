/**
 * The computers a team can live on, and which one the home shows: one at a
 * time, never two teams in one list (two computers may have an agent of the
 * same id). An agent's key is always the computer's and its own.
 */
import type { Computers } from "./types";

export type TeamComputer = {
	/** Null: the desktop this phone paired with. */
	id: string | null;
	name: string;
	icon: "monitor" | "server";
	online: boolean;
	/** Gone for longer than a blip: its team is the last one read. */
	away: boolean;
};

/** The desktop first, then its machines; the demo has only the one. */
export function teamComputers(computers: Computers | null): TeamComputer[] {
	if (!computers) return [{ id: null, name: "Computador", icon: "monitor", online: true, away: false }];
	return [
		{
			id: null,
			name: computers.home.name,
			icon: "monitor",
			online: computers.home.state.kind === "online",
			away: computers.homeAway,
		},
		...computers.machines.map(
			(machine): TeamComputer => ({
				id: machine.id,
				name: machine.name,
				icon: "server",
				online: machine.state.kind === "online",
				away: machine.away,
			}),
		),
	];
}

/** The team to open on: the one last picked, or one that answers while that is away. */
export function openingComputer(computers: TeamComputer[], last: string | null): TeamComputer {
	const preferred = computers.find((computer) => computer.id === last) ?? computers[0]!;
	if (!preferred.away) return preferred;
	return computers.find((computer) => computer.online) ?? preferred;
}

/**
 * The team on screen. `settled` once one was picked or answered: from there
 * a computer that goes away does not swap the team under the person.
 */
export function shownComputer(computers: TeamComputer[], settled: { id: string | null } | null, last: string | null): TeamComputer {
	return (settled && computers.find((computer) => computer.id === settled.id)) || openingComputer(computers, last);
}
