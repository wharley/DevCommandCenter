/**
 * Writing while the agent works, as the desktop does (`composer/queue.rs`):
 * a message waits in the session's queue (`POST .../queue`) and the desktop
 * sends it when the running turn ends; "Agora" steers the running turn
 * (`POST .../steer`) on a provider that takes guidance mid-turn, and guidance
 * that arrives as the turn wraps up (409 `steer_window_closed`) goes to the
 * queue instead of being lost. The queue itself is read from the session's
 * events, the same fold as the desktop's `project_turn_queue`.
 */
import type { CatalogProvider } from "./catalog.ts";
import type { SessionEventKind } from "./threadEvents.ts";

export type QueuedTurn = { id: string; prompt: string; createdAt: string };

/** The refusal the desktop answers when the turn is already closing. */
export const STEER_WINDOW_CLOSED = "steer_window_closed";

export type FollowUp = "queue" | "steer";

/** A running turn on a provider that takes guidance mid-turn. */
export function canSteer(provider: CatalogProvider | null | undefined): boolean {
	return provider?.capabilities?.supportsSteering === true;
}

export function queuePath(sessionId: string): string {
	return `/api/v1/sessions/${encodeURIComponent(sessionId)}/queue`;
}

export function steerPath(sessionId: string): string {
	return `/api/v1/sessions/${encodeURIComponent(sessionId)}/steer`;
}

export function queuedTurnPath(sessionId: string, queuedTurnId: string): string {
	return `${queuePath(sessionId)}/${encodeURIComponent(queuedTurnId)}`;
}

/**
 * Whether an error from `/steer` means "send it as the next message": the
 * desktop answers `{ ok: false, error: { code: "steer_window_closed" } }`.
 */
export function steerFellBack(error: unknown): boolean {
	if (!error || typeof error !== "object") return false;
	const body = (error as { body?: unknown }).body;
	const code = body && typeof body === "object" ? (body as { error?: { code?: unknown } }).error?.code : undefined;
	if (code === STEER_WINDOW_CLOSED) return true;
	const message = (error as { message?: unknown }).message;
	return typeof message === "string" && message.includes(STEER_WINDOW_CLOSED);
}

/**
 * One event's effect on the queue; `null` when the event is not about it.
 * Returns a new array so a held queue never changes under a render.
 */
export function applyQueueEvent(queue: QueuedTurn[], kind: SessionEventKind): QueuedTurn[] | null {
	switch (kind.type) {
		case "turn_queued": {
			const turn = queuedTurn(kind.queuedTurn);
			if (!turn) return queue;
			return [...queue.filter((item) => item.id !== turn.id), turn];
		}
		case "queued_turn_removed":
		case "queued_turn_dispatched": {
			const id = kind.queuedTurnId;
			return typeof id === "string" ? queue.filter((item) => item.id !== id) : queue;
		}
		case "turn_queue_reordered": {
			const ids = Array.isArray(kind.queuedTurnIds) ? kind.queuedTurnIds : [];
			return ids.flatMap((id) => queue.filter((item) => item.id === id));
		}
		default:
			return null;
	}
}

function queuedTurn(value: unknown): QueuedTurn | null {
	if (!value || typeof value !== "object") return null;
	const raw = value as Record<string, unknown>;
	if (typeof raw.id !== "string" || typeof raw.prompt !== "string") return null;
	return { id: raw.id, prompt: raw.prompt, createdAt: typeof raw.createdAt === "string" ? raw.createdAt : "" };
}
