import { classifyToolAction, t } from "./labels.ts";
import { readTestRun, testIsOpen, type TestRun } from "./testRun.ts";
import { applyQueueEvent, type QueuedTurn } from "./turnQueue.ts";

/**
 * Folds the raw `SessionEvent` stream into a flat list of "messages" that the
 * chat view can render in order. Each turn produces:
 *   - a `user` message from `turn_started.prompt`
 *   - one `assistant` message accumulating `turn_delta.content`
 *   - one collapsed `reasoning` block per `turn_reasoning_*` pair
 *   - one `tool` block per tool-call lifecycle
 *   - one `permission` block per pending permission request
 *
 * Designed to be incremental: pass the same `state` back in to apply later
 * events without re-walking history.
 */

export type RawSessionEvent = {
	eventId: string;
	sessionId: string;
	sequence: number;
	occurredAt: string;
	kind: SessionEventKind;
};

export type SessionEventKind = {
	type: string;
	turnId?: string;
	prompt?: string;
	content?: string;
	messageId?: string;
	phase?: "commentary" | "final_answer" | "unknown";
	label?: string;
	reasoningId?: string;
	toolCallId?: string;
	toolName?: string;
	toolInput?: unknown;
	output?: unknown;
	error?: string;
	requestId?: string;
	question?: string;
	choices?: Array<{ id: string; label: string }>;
	[k: string]: unknown;
};

export type ChatMessage =
	| {
			kind: "user";
			turnId: string;
			text: string;
			at: string;
			/** The access level the turn ran with, when the record carries it. */
			approvalPolicy?: string;
			/** Guidance given to the running turn (`turn_steered`), not a turn of its own. */
			steered?: boolean;
			/** Which stretch of the turn: each guidance opens the next one (keys stay unique). */
			part?: number;
	  }
	| {
			kind: "assistant";
			turnId: string;
			text: string;
			at: string;
			completed: boolean;
			aborted: boolean;
			part?: number;
	  }
	| {
			kind: "reasoning";
			turnId: string;
			id: string;
			label: string;
			at: string;
			completed: boolean;
	  }
	| {
			kind: "tool";
			turnId: string;
			toolCallId: string;
			toolName: string;
			input: unknown;
			output: unknown;
			error: string | null;
			status: "running" | "completed" | "failed";
			at: string;
	  }
	| {
			kind: "permission";
			turnId: string;
			requestId: string;
			question: string;
			choices: Array<{ id: string; label: string }>;
			at: string;
			resolved: boolean;
	  }
	| {
			kind: "system";
			id: string;
			text: string;
			/** The project a conversation without one became: its name stands out. */
			project?: string;
			at: string;
	  }
	| {
			/** An agent's test, as its last record says. */
			kind: "test";
			turnId: string;
			run: TestRun;
			/** The code changed after this result. */
			outdated: boolean;
			at: string;
	  };

export type ThreadState = {
	/** Highest sequence number already applied. */
	cursor: number;
	/** Messages in the order they will render. Mutated by `applyEvents`. */
	messages: ChatMessage[];
	/** Lookup tables so we can mutate in-place when later events arrive. */
	byTurn: Map<string, { user?: number; assistant?: number; part?: number }>;
	byTool: Map<string, number>;
	byReasoning: Map<string, number>;
	byPermission: Map<string, number>;
	byTest: Map<string, number>;
	/**
	 * The turn in flight, as the desktop counts it: opened by `turn_started`,
	 * closed by that turn's `turn_completed`/`turn_aborted` or the session's
	 * end. What "running" means on the phone — never a step left open.
	 */
	openTurnId: string | null;
	/** Follow-ups waiting for the running turn, in order (`turnQueue.ts`). */
	queue: QueuedTurn[];
};

type CorePayload = Record<string, unknown>;

export function createThreadState(): ThreadState {
	return {
		cursor: 0,
		messages: [],
		byTurn: new Map(),
		byTool: new Map(),
		byReasoning: new Map(),
		byPermission: new Map(),
		byTest: new Map(),
		openTurnId: null,
		queue: [],
	};
}

/**
 * A turn is over: it stops being the one in flight, and a step of it that
 * never heard its own end (a reasoning block or a tool call cut short) is
 * closed with it, so nothing in the thread keeps spinning.
 */
function closeTurn(state: ThreadState, turnId: string | null) {
	const closing = turnId ?? state.openTurnId;
	if (closing === null) return;
	if (state.openTurnId === closing) state.openTurnId = null;
	for (let i = state.messages.length - 1; i >= 0; i--) {
		const msg = state.messages[i];
		if (!msg) continue;
		if (msg.kind === "user") {
			if (msg.turnId === closing && !msg.steered) break;
			continue;
		}
		if (msg.kind === "reasoning" && msg.turnId === closing && !msg.completed) {
			state.messages[i] = { ...msg, completed: true };
		} else if (msg.kind === "tool" && msg.turnId === closing && msg.status === "running") {
			state.messages[i] = { ...msg, status: "completed" };
		} else if (msg.kind === "test" && msg.turnId === closing && testIsOpen(msg.run.phase)) {
			// A test its turn left without a report ended with it.
			state.messages[i] = { ...msg, run: { ...msg.run, phase: "stopped" } };
		}
	}
}

/** The code changed: what was tested before is of the code as it was. */
function outdateTests(state: ThreadState) {
	for (const index of state.byTest.values()) {
		const msg = state.messages[index];
		if (msg?.kind === "test" && !msg.outdated && (msg.run.phase === "passed" || msg.run.phase === "failed")) {
			state.messages[index] = { ...msg, outdated: true };
		}
	}
}

export function applyEvents(state: ThreadState, events: RawSessionEvent[]): ThreadState {
	// Sort defensively; SSE batches sometimes arrive slightly out of order.
	const ordered = [...events]
		.filter((e) => e.sequence > state.cursor)
		.sort((a, b) => a.sequence - b.sequence);

	const next: ThreadState = {
		cursor: state.cursor,
		messages: state.messages.slice(),
		byTurn: new Map(state.byTurn),
		byTool: new Map(state.byTool),
		byReasoning: new Map(state.byReasoning),
		byPermission: new Map(state.byPermission),
		byTest: new Map(state.byTest),
		openTurnId: state.openTurnId ?? null,
		queue: state.queue ?? [],
	};

	for (const event of ordered) {
		applyOne(next, event);
		next.cursor = event.sequence;
	}
	return next;
}

export function applyIncomingEvent(
	state: ThreadState,
	payload: unknown,
): ThreadState {
	if (isRawSessionEvent(payload)) {
		return applyEvents(state, [payload]);
	}

	const event = coreEventToRawSessionEvent(payload, state.cursor + 1);
	return event ? applyEvents(state, [event]) : state;
}

export function incomingEventSessionId(payload: unknown): string | null {
	if (isRawSessionEvent(payload)) {
		return payload.sessionId;
	}
	if (!payload || typeof payload !== "object") return null;
	const core = payload as CorePayload;
	const rawBody = Object.values(core).find(
		(value) => !!value && typeof value === "object",
	);
	if (!rawBody || typeof rawBody !== "object") return null;
	return stringField(rawBody as CorePayload, "session_id") ?? null;
}

export function incomingEventKindType(payload: unknown): string | null {
	if (isRawSessionEvent(payload)) {
		return payload.kind.type;
	}
	return coreEventToRawSessionEvent(payload, 0)?.kind.type ?? null;
}

function isRawSessionEvent(value: unknown): value is RawSessionEvent {
	if (!value || typeof value !== "object") return false;
	const candidate = value as Partial<RawSessionEvent>;
	return (
		typeof candidate.eventId === "string" &&
		typeof candidate.sessionId === "string" &&
		typeof candidate.sequence === "number" &&
		typeof candidate.occurredAt === "string" &&
		!!candidate.kind &&
		typeof candidate.kind === "object" &&
		typeof candidate.kind.type === "string"
	);
}

function coreEventToRawSessionEvent(
	payload: unknown,
	sequence: number,
): RawSessionEvent | null {
	if (!payload || typeof payload !== "object") return null;
	const core = payload as CorePayload;
	const [name, rawBody] =
		Object.entries(core).find(([, value]) => !!value && typeof value === "object") ?? [];
	if (!name || !rawBody || typeof rawBody !== "object") return null;

	const body = rawBody as CorePayload;
	const sessionId = stringField(body, "session_id");
	if (!sessionId) return null;

	const at = new Date().toISOString();
	const base = {
		eventId: `core:${name}:${sequence}`,
		sessionId,
		sequence,
		occurredAt: at,
	};

	switch (name) {
		case "sessionStarted":
			return {
				...base,
				kind: {
					type: "session_started",
					workspaceId: stringField(body, "workspace_id"),
					projectId: stringField(body, "project_id"),
					providerId: stringField(body, "provider_id"),
					model: stringField(body, "model"),
				},
			};
		case "sessionCompleted":
			return { ...base, kind: { type: "session_completed" } };
		case "sessionAborted":
			return {
				...base,
				kind: { type: "session_aborted", reason: stringField(body, "reason") },
			};
		case "sessionConversationBecameProject":
			return { ...base, kind: { type: "conversation_became_project", name: stringField(body, "name") } };
		case "sessionResumed":
			return { ...base, kind: { type: "session_resumed" } };
		case "sessionTurnStarted":
			return {
				...base,
				kind: {
					type: "turn_started",
					turnId: stringField(body, "turn_id"),
					prompt: stringField(body, "prompt") ?? "",
					planMode: booleanField(body, "plan_mode"),
				},
			};
		case "sessionTurnDelta":
			return {
				...base,
				kind: {
					type: "turn_delta",
					turnId: stringField(body, "turn_id"),
					content: stringField(body, "content") ?? "",
				},
			};
		case "sessionTurnAssistantMessageStarted":
			return {
				...base,
				kind: {
					type: "turn_assistant_message_started",
					turnId: stringField(body, "turn_id"),
					messageId: stringField(body, "message_id"),
					phase: assistantPhaseField(body, "phase"),
				},
			};
		case "sessionTurnAssistantMessageDelta":
			return {
				...base,
				kind: {
					type: "turn_assistant_message_delta",
					turnId: stringField(body, "turn_id"),
					messageId: stringField(body, "message_id"),
					content: stringField(body, "content") ?? "",
				},
			};
		case "sessionTurnAssistantMessageCompleted":
			return {
				...base,
				kind: {
					type: "turn_assistant_message_completed",
					turnId: stringField(body, "turn_id"),
					messageId: stringField(body, "message_id"),
					phase: assistantPhaseField(body, "phase"),
					content: stringField(body, "content"),
				},
			};
		case "sessionTurnReasoningStarted":
			return {
				...base,
				kind: {
					type: "turn_reasoning_started",
					turnId: stringField(body, "turn_id"),
					reasoningId: stringField(body, "reasoning_id"),
					label: stringField(body, "label") ?? "",
				},
			};
		case "sessionTurnReasoningCompleted":
			return {
				...base,
				kind: {
					type: "turn_reasoning_completed",
					turnId: stringField(body, "turn_id"),
					reasoningId: stringField(body, "reasoning_id"),
				},
			};
		case "sessionTurnToolCallStarted":
			return {
				...base,
				kind: {
					type: "turn_tool_call_started",
					turnId: stringField(body, "turn_id"),
					toolCallId: stringField(body, "tool_call_id"),
					toolName: stringField(body, "action") ?? stringField(body, "tool_name") ?? "tool",
					toolInput: {
						command: stringField(body, "command"),
						file: stringField(body, "file"),
					},
				},
			};
		case "sessionTurnToolCallUpdated":
			return {
				...base,
				kind: {
					type: "turn_tool_call_updated",
					turnId: stringField(body, "turn_id"),
					toolCallId: stringField(body, "tool_call_id"),
					detail: body.detail,
				},
			};
		case "sessionTurnToolCallCompleted":
			return {
				...base,
				kind: {
					type: "turn_tool_call_completed",
					turnId: stringField(body, "turn_id"),
					toolCallId: stringField(body, "tool_call_id"),
					detail: body.detail,
				},
			};
		case "sessionTurnToolCallFailed":
			return {
				...base,
				kind: {
					type: "turn_tool_call_failed",
					turnId: stringField(body, "turn_id"),
					toolCallId: stringField(body, "tool_call_id"),
					error: stringField(body, "reason") ?? t("conversation.toolCall.failedFallback"),
				},
			};
		case "sessionTurnPermissionRequested":
			return {
				...base,
				kind: {
					type: "turn_permission_requested",
					turnId: stringField(body, "turn_id"),
					requestId: stringField(body, "request_id"),
					question: permissionQuestion(body),
					choices: [
						{ id: "allow", label: "Permitir" },
						{ id: "deny", label: "Negar" },
					],
				},
			};
		case "sessionTurnPermissionResolved":
			return {
				...base,
				kind: {
					type: "turn_permission_resolved",
					turnId: stringField(body, "turn_id"),
					requestId: stringField(body, "request_id"),
					behavior: stringField(body, "behavior"),
				},
			};
		case "sessionTurnCompleted":
			return {
				...base,
				kind: { type: "turn_completed", turnId: stringField(body, "turn_id") },
			};
		case "sessionUsageLimitReached":
			return {
				...base,
				kind: {
					type: "usage_limit_reached",
					turnId: stringField(body, "turn_id"),
					resetsAt: stringField(body, "resets_at") ?? null,
					autoResume: booleanField(body, "auto_resume"),
				},
			};
		case "sessionUsageLimitResumed":
			return {
				...base,
				kind: { type: "usage_limit_resumed", automatic: booleanField(body, "automatic") },
			};
		case "sessionTurnAborted":
			return {
				...base,
				kind: {
					type: "turn_aborted",
					turnId: stringField(body, "turn_id"),
					reason: stringField(body, "reason"),
				},
			};
		default:
			return null;
	}
}

function stringField(source: CorePayload, key: string): string | undefined {
	const value = source[key];
	return typeof value === "string" ? value : undefined;
}

function assistantPhaseField(
	source: CorePayload,
	key: string,
): "commentary" | "final_answer" | "unknown" {
	const phase = stringField(source, key);
	return phase === "commentary" || phase === "final_answer" ? phase : "unknown";
}

function booleanField(source: CorePayload, key: string): boolean | undefined {
	const value = source[key];
	return typeof value === "boolean" ? value : undefined;
}

/** What a permission request asks, from its title, description, command or file. */
export function permissionQuestion(body: CorePayload): string {
	const text = [
		stringField(body, "title"),
		stringField(body, "description"),
		stringField(body, "command"),
		stringField(body, "file"),
	]
		.filter((value): value is string => !!value && value.trim().length > 0)
		.join("\n");
	return text || "Pedido de permissão";
}

function applyOne(state: ThreadState, event: RawSessionEvent) {
	const kind = event.kind ?? { type: "" };
	const turnId = kind.turnId ?? "";

	const queue = applyQueueEvent(state.queue, kind);
	if (queue) {
		state.queue = queue;
		return;
	}

	switch (kind.type) {
		case "turn_steered": {
			if (typeof kind.prompt !== "string" || !kind.prompt.trim()) break;
			// What the agent says after the guidance reads below it, as a new stretch.
			const refs = { ...(state.byTurn.get(turnId) ?? {}) };
			const part = (refs.part ?? 0) + 1;
			state.messages.push({ kind: "user", turnId, text: kind.prompt, at: event.occurredAt, steered: true, part });
			refs.assistant = undefined;
			refs.part = part;
			state.byTurn.set(turnId, refs);
			break;
		}

		case "session_started":
		case "session_resumed":
			pushSystem(state, event.eventId, "Sessão iniciada", event.occurredAt);
			break;

		case "session_completed":
			closeTurn(state, null);
			pushSystem(state, event.eventId, "Sessão finalizada", event.occurredAt);
			break;

		case "session_aborted":
			closeTurn(state, null);
			pushSystem(state, event.eventId, "Sessão abortada", event.occurredAt);
			break;

		case "conversation_became_project": {
			const name = typeof kind.name === "string" ? kind.name : "";
			const text = t("noProject.becameProject", { name });
			state.messages.push({ kind: "system", id: event.eventId, text, project: name, at: event.occurredAt });
			break;
		}

		case "usage_limit_reached": {
			// One line per stop; a reset reported later updates it.
			const id = `${USAGE_LIMIT_MESSAGE_PREFIX}${turnId}`;
			const resetsAt = typeof kind.resetsAt === "string" ? kind.resetsAt : null;
			const text = resetsAt
				? t("usageLimit.timelineWaiting", { time: clockTime(resetsAt) })
				: t("usageLimit.timelinePaused");
			const existing = state.messages.findIndex((m) => m.kind === "system" && m.id === id);
			if (existing >= 0) {
				if (resetsAt) state.messages[existing] = { kind: "system", id, text, at: event.occurredAt };
			} else {
				pushSystem(state, id, text, event.occurredAt);
			}
			break;
		}

		case "usage_limit_resumed":
			pushSystem(
				state,
				event.eventId,
				kind.automatic === true
					? t("usageLimit.timelineResumedAuto")
					: t("usageLimit.timelineResumedManual"),
				event.occurredAt,
			);
			break;

		case "turn_started": {
			const text = typeof kind.prompt === "string" ? kind.prompt : "";
			state.openTurnId = turnId;
			const refs = state.byTurn.get(turnId) ?? {};
			if (refs.user !== undefined) {
				break;
			}
			state.messages.push({
				kind: "user",
				turnId,
				text,
				at: event.occurredAt,
				...(typeof kind.approvalPolicy === "string" ? { approvalPolicy: kind.approvalPolicy } : {}),
			});
			refs.user = state.messages.length - 1;
			state.byTurn.set(turnId, refs);
			break;
		}

		case "turn_delta":
		case "turn_assistant_message_delta": {
			const refs = state.byTurn.get(turnId) ?? {};
			if (refs.assistant === undefined) {
				state.messages.push({
					kind: "assistant",
					turnId,
					text: "",
					at: event.occurredAt,
					completed: false,
					aborted: false,
					...(refs.part ? { part: refs.part } : {}),
				});
				refs.assistant = state.messages.length - 1;
				state.byTurn.set(turnId, refs);
			}
			const msg = state.messages[refs.assistant!] as Extract<
				ChatMessage,
				{ kind: "assistant" }
			>;
			msg.text += typeof kind.content === "string" ? kind.content : "";
			break;
		}

		case "turn_assistant_message_completed": {
			const refs = state.byTurn.get(turnId);
			if (
				refs?.assistant !== undefined &&
				kind.phase === "final_answer" &&
				typeof kind.content === "string"
			) {
				const msg = state.messages[refs.assistant] as Extract<
					ChatMessage,
					{ kind: "assistant" }
				>;
				msg.text = kind.content;
			}
			break;
		}

		case "turn_completed": {
			closeTurn(state, turnId);
			const refs = state.byTurn.get(turnId);
			if (refs?.assistant !== undefined) {
				const msg = state.messages[refs.assistant] as Extract<
					ChatMessage,
					{ kind: "assistant" }
				>;
				msg.completed = true;
			}
			break;
		}

		case "turn_aborted": {
			closeTurn(state, turnId);
			const refs = state.byTurn.get(turnId);
			if (refs?.assistant !== undefined) {
				const msg = state.messages[refs.assistant] as Extract<
					ChatMessage,
					{ kind: "assistant" }
				>;
				msg.completed = true;
				msg.aborted = true;
			}
			break;
		}

		case "turn_reasoning_started": {
			const id =
				typeof kind.reasoningId === "string" ? kind.reasoningId : event.eventId;
			if (state.byReasoning.has(id)) {
				break;
			}
			state.messages.push({
				kind: "reasoning",
				turnId,
				id,
				label: typeof kind.label === "string" ? kind.label : "",
				at: event.occurredAt,
				completed: false,
			});
			state.byReasoning.set(id, state.messages.length - 1);
			break;
		}

		case "turn_reasoning_completed": {
			const id = typeof kind.reasoningId === "string" ? kind.reasoningId : "";
			const idx = state.byReasoning.get(id);
			if (idx !== undefined) {
				(
					state.messages[idx] as Extract<ChatMessage, { kind: "reasoning" }>
				).completed = true;
			}
			break;
		}

		case "turn_tool_call_started": {
			const id =
				typeof kind.toolCallId === "string" ? kind.toolCallId : event.eventId;
			if (state.byTool.has(id)) {
				break;
			}
			state.messages.push({
				kind: "tool",
				turnId,
				toolCallId: id,
				toolName:
					typeof kind.toolName === "string"
						? kind.toolName
						: typeof kind.action === "string"
							? kind.action
							: "tool",
				// Live events nest the target; stored ones keep it beside the action.
				input: kind.toolInput ?? { command: kind.command, file: kind.file },
				output: null,
				error: null,
				status: "running",
				at: event.occurredAt,
			});
			state.byTool.set(id, state.messages.length - 1);
			const started = state.messages[state.messages.length - 1];
			if (started?.kind === "tool" && classifyToolAction(started.toolName) === "edit") outdateTests(state);
			break;
		}

		case "test_run_updated": {
			const run = readTestRun(kind.run);
			if (!run) break;
			const index = state.byTest.get(run.id);
			const known = index === undefined ? undefined : state.messages[index];
			if (index !== undefined && known?.kind === "test") {
				// Taking the result to the pull request does not make it newer.
				state.messages[index] = { ...known, run, outdated: known.outdated && !testIsOpen(run.phase) };
				break;
			}
			state.messages.push({ kind: "test", turnId, run, outdated: false, at: event.occurredAt });
			state.byTest.set(run.id, state.messages.length - 1);
			break;
		}

		case "turn_tool_call_updated": {
			// Claude names the command or file only after the call started.
			const idx = state.byTool.get(typeof kind.toolCallId === "string" ? kind.toolCallId : "");
			if (idx !== undefined) {
				const msg = state.messages[idx] as Extract<ChatMessage, { kind: "tool" }>;
				msg.input = withDetailTarget(msg.input, kind.detail);
			}
			break;
		}

		case "turn_tool_call_completed": {
			const id =
				typeof kind.toolCallId === "string" ? kind.toolCallId : "";
			const idx = state.byTool.get(id);
			if (idx !== undefined) {
				const msg = state.messages[idx] as Extract<ChatMessage, { kind: "tool" }>;
				msg.status = "completed";
				const detail = kind.detail as { output?: unknown } | null | undefined;
				msg.output = kind.output ?? detail?.output ?? null;
				msg.input = withDetailTarget(msg.input, kind.detail);
			}
			break;
		}

		case "turn_tool_call_failed": {
			const id =
				typeof kind.toolCallId === "string" ? kind.toolCallId : "";
			const idx = state.byTool.get(id);
			if (idx !== undefined) {
				const msg = state.messages[idx] as Extract<ChatMessage, { kind: "tool" }>;
				msg.status = "failed";
				msg.error =
					typeof kind.error === "string"
						? kind.error
						: typeof kind.reason === "string"
							? kind.reason
							: t("conversation.toolCall.failedFallback");
			}
			break;
		}

		case "turn_permission_requested": {
			const id =
				typeof kind.requestId === "string" ? kind.requestId : event.eventId;
			if (state.byPermission.has(id)) {
				break;
			}
			const choices = Array.isArray(kind.choices)
				? (kind.choices as Array<{ id: string; label: string }>)
				: [
						{ id: "allow", label: "Permitir" },
						{ id: "deny", label: "Negar" },
					];
			state.messages.push({
				kind: "permission",
				turnId,
				requestId: id,
				question:
					typeof kind.question === "string"
						? kind.question
						: permissionQuestion(kind),
				choices,
				at: event.occurredAt,
				resolved: false,
			});
			state.byPermission.set(id, state.messages.length - 1);
			break;
		}

		case "turn_permission_resolved": {
			const id = typeof kind.requestId === "string" ? kind.requestId : "";
			const idx = state.byPermission.get(id);
			if (idx !== undefined) {
				(
					state.messages[idx] as Extract<ChatMessage, { kind: "permission" }>
				).resolved = true;
			}
			break;
		}

		default:
			// Unknown event types — silently skip. We do NOT log to keep the
			// console quiet for forward compatibility (server may emit new
			// kinds without breaking old clients).
			break;
	}
}

/** The call's input with the command/file a later `ToolCallDetail` filled in. */
function withDetailTarget(input: unknown, detail: unknown): unknown {
	if (!detail || typeof detail !== "object") return input;
	const { command, file } = detail as { command?: unknown; file?: unknown };
	const base = input && typeof input === "object" ? (input as Record<string, unknown>) : {};
	const next = { ...base };
	if (typeof command === "string" && command) next.command = command;
	if (typeof file === "string" && file) next.file = file;
	return next;
}

const USAGE_LIMIT_MESSAGE_PREFIX = "usage-limit:";

function clockTime(iso: string): string {
	const at = new Date(iso);
	return Number.isNaN(at.getTime())
		? iso
		: at.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
}

/**
 * The latest turn stopped on the plan's usage limit and nothing came after
 * it: the thread offers "Continuar" (`POST …/usage-limit/resume`).
 */
export function stoppedByUsageLimit(messages: ChatMessage[]): boolean {
	for (let i = messages.length - 1; i >= 0; i--) {
		const m = messages[i];
		if (!m) continue;
		if (m.kind === "system") {
			if (m.id.startsWith(USAGE_LIMIT_MESSAGE_PREFIX)) return true;
			continue;
		}
		if (m.kind === "assistant" || m.kind === "tool" || m.kind === "reasoning") continue;
		return false;
	}
	return false;
}

function pushSystem(
	state: ThreadState,
	id: string,
	text: string,
	at: string,
) {
	state.messages.push({ kind: "system", id, text, at });
}
