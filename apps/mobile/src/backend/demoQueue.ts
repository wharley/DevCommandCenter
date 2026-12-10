import { STEER_WINDOW_CLOSED, type QueuedTurn } from "@dcc/mobile-core";

import { ApiError } from "./types";

/**
 * The demo's follow-up queue, shaped like the desktop's: a message written
 * while the agent works waits here and leaves as the next turn when the
 * current one completes (an abort leaves it waiting, as on the desktop).
 */
export class DemoTurnQueue {
	private queues = new Map<string, QueuedTurn[]>();
	private counter = 0;

	/** `POST /sessions/:id/queue`: refused without a turn, like the desktop. */
	enqueue(sessionId: string, openTurn: string | null, prompt: string): { turnQueued: QueuedTurn } {
		if (!openTurn) throw new ApiError(400, "follow-ups can only be queued while a turn is active");
		const queuedTurn: QueuedTurn = { id: `demo-queued-${++this.counter}`, prompt, createdAt: new Date().toISOString() };
		this.queues.set(sessionId, [...(this.queues.get(sessionId) ?? []), queuedTurn]);
		return { turnQueued: queuedTurn };
	}

	/** `DELETE /sessions/:id/queue/:queuedTurnId`; false when it already left. */
	remove(sessionId: string, queuedTurnId: string): boolean {
		const queue = this.queues.get(sessionId) ?? [];
		const next = queue.filter((turn) => turn.id !== queuedTurnId);
		this.queues.set(sessionId, next);
		return next.length !== queue.length;
	}

	/** The next message to send once a turn completes. */
	shift(sessionId: string): QueuedTurn | null {
		const queue = this.queues.get(sessionId) ?? [];
		const [first, ...rest] = queue;
		this.queues.set(sessionId, rest);
		return first ?? null;
	}
}

/** `POST /sessions/:id/steer` without an open turn: the window already closed. */
export function steerWindowClosed(): ApiError {
	return new ApiError(409, "O turno já está fechando.", {
		ok: false,
		error: { code: STEER_WINDOW_CLOSED, message: "O turno já está fechando." },
	});
}
