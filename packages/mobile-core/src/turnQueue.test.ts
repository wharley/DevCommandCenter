import { describe, expect, it } from "vitest";
import { applyEvents, createThreadState, type RawSessionEvent, type SessionEventKind } from "./threadEvents.ts";
import { groupMessages } from "./timeline.ts";
import { canSteer, steerFellBack } from "./turnQueue.ts";

let seq = 0;
const event = (kind: SessionEventKind): RawSessionEvent => ({
	eventId: `e${++seq}`,
	sessionId: "s",
	sequence: seq,
	occurredAt: "2026-12-10T12:00:00Z",
	kind,
});
const queued = (id: string, prompt: string) =>
	event({ type: "turn_queued", queuedTurn: { id, prompt, createdAt: "2026-12-10T12:00:00Z", sessionId: "s" } });

describe("turn queue", () => {
	it("folds the queue like the desktop's project_turn_queue", () => {
		seq = 0;
		const state = applyEvents(createThreadState(), [
			event({ type: "turn_started", turnId: "t1", prompt: "faz" }),
			queued("q1", "roda os testes"),
			queued("q2", "abre o PR"),
			queued("q3", "rascunho"),
			event({ type: "turn_queue_reordered", queuedTurnIds: ["q3", "q1", "q2"] }),
			event({ type: "queued_turn_removed", queuedTurnId: "q1" }),
		]);
		expect(state.queue.map((turn) => turn.id)).toEqual(["q3", "q2"]);
		const after = applyEvents(state, [event({ type: "queued_turn_dispatched", queuedTurnId: "q3", turnId: "t2" })]);
		expect(after.queue.map((turn) => turn.prompt)).toEqual(["abre o PR"]);
		// The held state never changes under a render.
		expect(state.queue).toHaveLength(2);
	});

	it("shows guidance as the person's bubble without closing the turn early", () => {
		seq = 0;
		const state = applyEvents(createThreadState(), [
			event({ type: "turn_started", turnId: "t1", prompt: "faz" }),
			event({ type: "turn_tool_call_started", turnId: "t1", toolCallId: "c1", toolName: "Bash" }),
			event({ type: "turn_steered", turnId: "t1", prompt: "usa o mesmo componente" }),
			event({ type: "turn_completed", turnId: "t1" }),
		]);
		const steer = state.messages.find((m) => m.kind === "user" && m.steered);
		expect(steer).toMatchObject({ text: "usa o mesmo componente" });
		const tool = state.messages.find((m) => m.kind === "tool");
		expect(tool).toMatchObject({ status: "completed" });
		expect(state.openTurnId).toBeNull();
	});

	it("puts what the agent says after guidance below it, with keys of its own", () => {
		seq = 0;
		const state = applyEvents(createThreadState(), [
			event({ type: "turn_started", turnId: "t1", prompt: "faz" }),
			event({ type: "turn_delta", turnId: "t1", content: "Achei a causa." }),
			event({ type: "turn_steered", turnId: "t1", prompt: "usa 60 s" }),
			event({ type: "turn_delta", turnId: "t1", content: "Combinado." }),
		]);
		expect(state.messages.map((m) => (m.kind === "user" || m.kind === "assistant" ? `${m.kind}:${m.text}` : m.kind))).toEqual([
			"user:faz",
			"assistant:Achei a causa.",
			"user:usa 60 s",
			"assistant:Combinado.",
		]);
		const keys = groupMessages(state.messages).map((item) => item.key);
		expect(new Set(keys).size).toBe(keys.length);
	});

	it("steers only providers that take guidance, and falls back on a closing turn", () => {
		const provider = (supportsSteering: boolean) => ({ id: "x", label: "x", models: [], capabilities: { supportsSteering } });
		expect(canSteer(provider(true))).toBe(true);
		expect(canSteer(provider(false))).toBe(false);
		expect(canSteer(null)).toBe(false);
		expect(steerFellBack({ status: 409, body: { ok: false, error: { code: "steer_window_closed" } } })).toBe(true);
		expect(steerFellBack({ status: 409, body: { ok: false, error: { code: "agentLimitReached" } } })).toBe(false);
	});
});
