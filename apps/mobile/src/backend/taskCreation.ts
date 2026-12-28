/**
 * One task being created on the computer: `POST /api/v1/mobile/tasks`
 * (idempotent by `requestId`), then its progress until the session exists.
 *
 * The person is back on the home by then and may lock the phone, so a dropped
 * connection is not a failed creation: it asks again, and only gives up after
 * a while. The same request can always be sent again without making two tasks.
 */
import { onMachine, type taskRequestBody, type TaskProgress } from "@dcc/mobile-core";
import { ApiError, errorMessage, type Backend } from "./types";

export type TaskRequest = {
	body: ReturnType<typeof taskRequestBody>;
	/** The paired machine the task is made on; null: this computer. */
	machineId: string | null;
};

export type CreationOutcome =
	| { kind: "started"; sessionId: string }
	/**
	 * `sessionId`: the session exists but its first turn failed — it can still
	 * be opened. `settled`: the computer is done with this `requestId`, so
	 * another try needs a new one.
	 */
	| { kind: "failed"; error: string; sessionId?: string; settled: boolean };

const POLL_MS = 800;
/** Worktree creation plus setup scripts can take a while on big repositories. */
const GIVE_UP_MS = 3 * 60_000;
/** Sends that got no answer before saying so. */
const SEND_TRIES = 3;

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/** Resolves to null when `cancelled` (the connection it ran on is gone). */
export async function createTask(
	backend: Backend,
	request: TaskRequest,
	cancelled: () => boolean = () => false,
	/** The session exists; its first turn may still be starting. */
	onSession: (sessionId: string) => void = () => {},
): Promise<CreationOutcome | null> {
	const send = () => backend.request<TaskProgress>("POST", onMachine("/api/v1/mobile/tasks", request.machineId), request.body);
	const progressPath = onMachine(`/api/v1/mobile/tasks/${encodeURIComponent(request.body.requestId)}`, request.machineId);

	let progress: TaskProgress | null = null;
	for (let attempt = 1; !progress; attempt += 1) {
		try {
			progress = await send();
		} catch (error) {
			if (cancelled()) return null;
			if (error instanceof ApiError || attempt >= SEND_TRIES) {
				return { kind: "failed", error: errorMessage(error, "Falha ao criar a tarefa."), settled: false };
			}
			await wait(POLL_MS * 2);
			if (cancelled()) return null;
		}
	}

	let known: string | undefined;
	const deadline = Date.now() + GIVE_UP_MS;
	while (progress.state === "creating") {
		if (progress.sessionId && progress.sessionId !== known) {
			known = progress.sessionId;
			onSession(known);
		}
		await wait(POLL_MS);
		if (cancelled()) return null;
		try {
			progress = await backend.request<TaskProgress>("GET", progressPath);
		} catch (error) {
			if (cancelled()) return null;
			if (error instanceof ApiError) {
				return { kind: "failed", error: errorMessage(error, "Falha ao criar a tarefa."), settled: false };
			}
		}
		if (progress.state === "creating" && Date.now() > deadline) {
			return {
				kind: "failed",
				error: "O computador ainda está criando a tarefa. Ela aparece na lista quando o agente começar.",
				settled: false,
			};
		}
	}
	if (cancelled()) return null;
	if (progress.state === "started" && progress.sessionId) return { kind: "started", sessionId: progress.sessionId };
	return {
		kind: "failed",
		error: progress.error ?? "O computador não conseguiu criar a tarefa.",
		sessionId: progress.sessionId,
		settled: true,
	};
}
