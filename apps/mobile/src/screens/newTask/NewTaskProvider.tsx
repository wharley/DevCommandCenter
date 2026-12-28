/**
 * What the home and its project sheet share about new tasks: whether the
 * composer is open (and for which project), and the tasks sent from here that
 * the computer is still creating — they show under "Rodando" until the list
 * has them.
 */
import * as Crypto from "expo-crypto";
import { createContext, use, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useBackend } from "../../backend/session";
import type { Backend } from "../../backend/types";
import { createTask, type TaskRequest } from "../../backend/taskCreation";
import { haptic } from "../../ui/haptics";
import { useHomeData } from "../homeData";

export type Creation = {
	id: string;
	request: TaskRequest;
	/** The project's name, for the row. */
	place: string;
	/** The session, once it exists (the list may not have it yet). */
	sessionId: string | null;
	error: string | null;
	settled: boolean;
};

type NewTask = {
	open: boolean;
	/** The project the composer was asked to open on ("Nova tarefa aqui"). */
	wanted: string | null;
	start(repositoryId?: string | null): void;
	close(): void;
	creations: Creation[];
	create(request: TaskRequest, place: string): void;
	retry(creation: Creation): void;
	discard(id: string): void;
};

const NewTaskContext = createContext<NewTask | null>(null);

export function NewTaskProvider({ children }: { children: ReactNode }) {
	const backend = useBackend();
	const { scan, refresh } = useHomeData();
	const [composer, setComposer] = useState<{ open: boolean; wanted: string | null }>({ open: false, wanted: null });
	const [creations, setCreations] = useState<Creation[]>([]);
	const refreshRef = useRef(refresh);
	refreshRef.current = refresh;
	const current = useRef<Backend | null>(backend);

	// Another connection: what was being created there is not followed here.
	useEffect(() => {
		current.current = backend;
		setCreations([]);
		return () => {
			current.current = null;
		};
	}, [backend]);

	const follow = useCallback(
		(creation: Creation) => {
			const started = (sessionId: string) =>
				setCreations((list) => list.map((item) => (item.id === creation.id ? { ...item, sessionId } : item)));
			void createTask(backend, creation.request, () => current.current !== backend, started).then((outcome) => {
				if (!outcome) return;
				if (outcome.kind === "started") started(outcome.sessionId);
				else {
					// Said even if the list already took its row: this is where the reason shows.
					const refused = { ...creation, error: outcome.error, sessionId: outcome.sessionId ?? null, settled: outcome.settled };
					setCreations((list) => [refused, ...list.filter((item) => item.id !== creation.id)]);
				}
				if (outcome.kind === "failed") haptic("warning");
				void refreshRef.current();
			});
		},
		[backend],
	);

	const add = useCallback(
		(request: TaskRequest, place: string) => {
			const creation: Creation = { id: request.body.requestId, request, place, sessionId: null, error: null, settled: false };
			setCreations((list) => [creation, ...list.filter((item) => item.id !== creation.id)]);
			follow(creation);
		},
		[follow],
	);

	const discard = useCallback((id: string) => setCreations((list) => list.filter((item) => item.id !== id)), []);

	const retry = useCallback(
		(creation: Creation) => {
			discard(creation.id);
			// The id stays while the computer may still be on it: sending again
			// resumes the same creation instead of starting another.
			const requestId = creation.settled ? Crypto.randomUUID() : creation.id;
			add({ ...creation.request, body: { ...creation.request.body, requestId } }, creation.place);
		},
		[add, discard],
	);

	const listed = useMemo(() => new Set((scan?.sessions ?? []).map((s) => s.sessionId)), [scan]);
	// The list took over the ones that started: dropped for good, so one that
	// later leaves the list (archived, concluded) does not come back here.
	useEffect(() => {
		const waiting = (item: Creation) => item.error !== null || !item.sessionId || !listed.has(item.sessionId);
		setCreations((list) => (list.every(waiting) ? list : list.filter(waiting)));
	}, [creations, listed]);

	const start = useCallback((repositoryId?: string | null) => setComposer({ open: true, wanted: repositoryId ?? null }), []);
	const close = useCallback(() => setComposer({ open: false, wanted: null }), []);

	const value = useMemo<NewTask>(
		() => ({ ...composer, start, close, creations, create: add, retry, discard }),
		[composer, start, close, creations, add, retry, discard],
	);
	return <NewTaskContext value={value}>{children}</NewTaskContext>;
}

export function useNewTask(): NewTask {
	const value = use(NewTaskContext);
	if (!value) throw new Error("useNewTask outside NewTaskProvider");
	return value;
}
