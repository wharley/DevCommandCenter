/**
 * The teams for the home's "Equipe" and the conversation (`@dcc/mobile-core`
 * residentAgents), each computer's its own (`teams.ts`): read on open, after
 * the stream's lifecycle events (a turn started or ended), when a computer
 * comes back, when the app comes back to the front and once a minute while
 * it is up.
 *
 * The home opens on a team that answers (`teamComputers.ts`), again each
 * time the app comes back; once one answered, or the person picked one, it
 * stays.
 */
import { createContext, use, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { AppState } from "react-native";
import { useComputers, useSession } from "./session";
import { shownComputer, teamComputers, type TeamComputer } from "./teamComputers";
import { NO_TEAM, Teams, type Team } from "./teams";
import { loadTeamComputer, saveTeamComputer } from "./teamStore";
import type { Backend } from "./types";

const POLL_MS = 60_000;
/** Lifecycle events come in bursts: one read after them. */
const SETTLE_MS = 600;

export type TeamsState = {
	/** Every computer with a team, the desktop first. */
	computers: TeamComputer[];
	/** The one on screen. */
	shown: TeamComputer;
	team: (computer: string | null) => Team;
	refresh: (computer: string | null) => void;
	choose: (computer: string | null) => void;
};

const ResidentAgentsContext = createContext<TeamsState | null>(null);

export function ResidentAgentsProvider({ children }: { children: ReactNode }) {
	const { session } = useSession();
	if (session.status !== "remote" && session.status !== "demo") return children;
	return <Live backend={session.backend}>{children}</Live>;
}

function Live({ backend, children }: { backend: Backend; children: ReactNode }) {
	const known = useComputers();
	const computers = useMemo(() => teamComputers(known), [known]);
	const [version, setVersion] = useState(0);
	const [teams, setTeams] = useState<Teams | null>(null);
	const [last, setLast] = useState<string | null>(null);
	const [settled, setSettled] = useState<{ id: string | null } | null>(null);
	/** An answer from before the app came back does not settle anything. */
	const openedAt = useRef(0);

	useEffect(() => {
		void loadTeamComputer().then(setLast);
	}, []);

	useEffect(() => {
		const reader = new Teams(backend, () => setVersion((current) => current + 1));
		setTeams(reader);
		let settle: ReturnType<typeof setTimeout> | null = null;
		const later = () => {
			if (settle) clearTimeout(settle);
			settle = setTimeout(() => reader.readAll(), SETTLE_MS);
		};
		const stop = backend.subscribe(() => "/api/v1/events/stream?kinds=lifecycle", {
			onOpen: (reopened) => {
				if (reopened) reader.readAll();
			},
			onEvent: () => later(),
		});
		const poll = setInterval(() => {
			if (AppState.currentState === "active") reader.readAll();
		}, POLL_MS);
		let left = false;
		const appState = AppState.addEventListener("change", (state) => {
			if (state === "background") left = true;
			if (state !== "active") return;
			if (left) {
				left = false;
				openedAt.current = Date.now();
				setSettled(null);
			}
			reader.readAll();
		});
		return () => {
			stop();
			clearInterval(poll);
			if (settle) clearTimeout(settle);
			appState.remove();
			reader.dispose();
		};
	}, [backend]);

	const ids = JSON.stringify(computers.map((computer) => computer.id));
	useEffect(() => teams?.keep(JSON.parse(ids) as Array<string | null>), [teams, ids]);

	// Back after being away: what is held of it is only who is in it.
	const wasOnline = useRef<Set<string | null> | null>(null);
	useEffect(() => {
		if (!teams) return;
		const online = new Set(computers.filter((computer) => computer.online).map((computer) => computer.id));
		for (const id of online) if (wasOnline.current && !wasOnline.current.has(id)) teams.read(id);
		wasOnline.current = online;
	}, [teams, computers]);

	const shown = shownComputer(computers, settled, last);
	const answeredAt = teams?.team(shown.id).answeredAt ?? 0;
	useEffect(() => {
		if (!settled && answeredAt > openedAt.current) setSettled({ id: shown.id });
	}, [settled, answeredAt, shown.id]);

	const choose = useCallback((id: string | null) => {
		setSettled({ id });
		setLast(id);
		saveTeamComputer(id);
	}, []);

	const value = useMemo(
		(): TeamsState => ({
			computers,
			shown,
			team: (id) => teams?.team(id) ?? NO_TEAM,
			refresh: (id) => teams?.read(id),
			choose,
		}),
		// `version`: a team changed.
		// eslint-disable-next-line react-hooks/exhaustive-deps
		[computers, shown, teams, version, choose],
	);
	return <ResidentAgentsContext value={value}>{children}</ResidentAgentsContext>;
}

export function useTeams(): TeamsState {
	const value = use(ResidentAgentsContext);
	if (!value) throw new Error("useTeams outside ResidentAgentsProvider");
	return value;
}
