/**
 * The team of the demo desktop (`demo.ts`), as the approved mockup tells
 * it: the Coordinator and four teammates in one conversation. The person
 * asked for the pay button on the iPhone SE; the Coordinator passed it to
 * Frontend, whose task runs live; Frontend called QA, who asks which
 * browsers to test (a tap answers) and to run the tests; Backend stopped (the one red line);
 * the Reviewer's older answer suggests passing the turn to Frontend. Same
 * paths and shapes as the real desktop (`/api/v1/mobile/room`,
 * `/mobile/agents`).
 *
 * Whoever is written to works live (its steps, then its answer streaming)
 * before it answers — the Coordinator when no one is called with @;
 * writing again while it works queues the message; "Parar" stops it and
 * "Tentar de novo" sends the prompt again; each answer's steps open. The
 * turns are read from the clock on each read, no timer drives them.
 *
 * The desktop's cards come too: Backend's finished task (woken by "CI
 * falhou"), the Reviewer's pull request review with "Pode aprovar", a
 * check-in, the Coordinator's proposal of a Docs agent and a reply to
 * send on Slack; 👍 / 👎 under an answer stay, and a rule kept after a 👎
 * is accepted.
 */
import { ApiError } from "./types";

type Line = {
	key: string;
	agentId: string;
	sessionId: string;
	speaker: "person" | "agent";
	text: string;
	at: string;
	receipt: { seconds: number; tokens: number } | null;
	steps?: unknown;
	task?: unknown;
	turnId?: string;
	handoff?: { to: string; toName: string; request: string; state: "pending" | "passed" | "auto" };
	reaction?: "up" | "down" | null;
};

type Card = Record<string, unknown>;

/** An agent at work in the conversation, read from the clock. */
type Turn = { agentId: string; sessionId: string; turnId: string; startedAt: number; prompt: string };

/** What a demo turn does, by milliseconds since it started. */
const SCRIPT: Array<{ at: number; end: number; kind: string; target: string }> = [
	{ at: 300, end: 1800, kind: "read", target: "src/checkout/Footer.tsx" },
	{ at: 1800, end: 2900, kind: "search", target: "safe-area-inset-bottom" },
	{ at: 2900, end: 4600, kind: "command", target: "yarn test checkout" },
	{ at: 4600, end: 5600, kind: "edit", target: "src/checkout/Footer.tsx" },
];
const WRITE_AT = 5800;
const TURN_MS = 8600;
const ANSWER =
	"Anotado. No modo demonstração eu leio, rodo os testes e respondo isto; com o DCC no computador, a resposta vem do agente de verdade.";
/** The steps an answer lists when opened. */
const STEPS = [
	{ kind: "read", target: "src/checkout/Footer.tsx", failed: false },
	{ kind: "search", target: "safe-area-inset-bottom", failed: false },
	{ kind: "command", target: "yarn test checkout", failed: true },
	{ kind: "edit", target: "src/checkout/Footer.tsx", failed: false },
	{ kind: "command", target: "yarn test checkout", failed: false },
];

const COORDINATOR = "demo-coord";
const AGENTS = [
	{ id: COORDINATOR, name: "Coordenador", preset: "guide", avatar: { color: "ink", arms: 3, eyes: "round", shape: "octopus", accessory: "none" } },
	{ id: "demo-front", name: "Frontend", preset: null, avatar: { color: "blue", arms: 3, eyes: "round", shape: "drop", accessory: "none" } },
	{ id: "demo-qa", name: "QA", preset: null, avatar: { color: "violet", arms: 3, eyes: "round", shape: "ghost", accessory: "none" } },
	{ id: "demo-back", name: "Backend", preset: null, avatar: { color: "green", arms: 3, eyes: "round", shape: "block", accessory: "none" } },
	{ id: "demo-rev", name: "Revisor", preset: "reviewer", avatar: { color: "orange", arms: 3, eyes: "round", shape: "cat", accessory: "none" } },
];
const nameOf = (id: string) => AGENTS.find((agent) => agent.id === id)?.name ?? "";

/** The session a demo line opens: one of the demo's finished threads. */
const THREAD = "demo-s4";
const APPROVAL_SESSION = "demo-room-qa-run";
const QUESTION_SESSION = "demo-room-qa";
const TASK_TITLE = "Botão de pagar some no iPhone SE";
/** QA's question, as the thread's card reads it: the recommended answer marked. */
const QUESTION = [
	{
		id: "browsers",
		header: "",
		question: "Em quais navegadores eu testo?",
		options: [
			{ label: "Chrome e Safari (Recommended)", description: "" },
			{ label: "Só Safari", description: "" },
			{ label: "Todos, com Firefox", description: "" },
		],
	},
];

/** The pictures Frontend's answer cites, as the computer would serve them. */
const SHOTS: Record<string, string> = {
	"/demo/prints/antes-iphone-se.png": "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAIQAAABcCAIAAAAgS4qyAAABZ0lEQVR42u3dsUrDQBjA8fTo5iClQ4Z20El8HMHHFHwccTJDHBxCcNAiOjiIIg5Oet8X7vd/gVzvx90lLTSr58NLpxwVUwBDMGAIxvJaR114mubM87LdbprA+GDY7/rMGOP9Q32SVeXnjGmakzP8IKnpUUj80n7X19xOC4k8Hu6m2ru1XeiyqLw4rAzPGZ/d3N7VvNz52altKoVEyBWXgRE1L5k9nBkw4rbvzMdG5MqoPy/JD/Dgu6nks+PMgCEYSnRmzI9P2WZkc3zU4spIKBE7qkIiz9icGQ5wwYAhGDAEA4ZgwBAMGGoOI/Cb6rRjK23+cpBzVOtmP7ltSjBgCAYMwYAhGDAEA4ZgCAYMwYAhGDAEA4ZgwBAMGIIhGDAEA4ZgwBAMGILR+Y/CP6sfh9dxWO409V339v8vX7IybFOCAUMwYAgGDMGAIRgwFFXtl7N/7+TqIuekDJfXzWEkJIliyIKhr94BuR1bN8jUMb0AAAAASUVORK5CYII=",
	"/demo/prints/depois-iphone-se.png": "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAIQAAABcCAIAAAAgS4qyAAABjElEQVR42u3dMU7DQBAFUMdKR4EsFy6ShgpxFq7A8bgCZ0FUNFCksCwKQHQpIqSIAiGK3W/t+xfwZh+zs04kZvPx+dVJRnpbAENgwBAY68u21oPneUnel3EcmsA4Mex3UzLGy+uhPMmm8HvGPC/hDD9ISnr0JH7JfjeVPE57EjkeblPtXW1XWhaFi0NleM/4zuPTc8nH3VxfOaYiJKo8cR0YtfYl2UPPgFHv+E5uGzUro/y+hDfwyrep8N3RM2AIDAnqGcvbe9qODJcXLVZGoETdVfUkctamZ2jgAgOGwIAhMGAIDBgCA4Y0h1Hxm+rYtfVt/nKQuapts5/cMSUwYAgMGAIDhsCAITBgCAyBAUNgwBAYMAQGDIEBQ2DAEBgCA4bA6PxXnb9mur/N2Y7D3UOjGFEM50uqReKY0jMiy6L62lSGyhAYMCQeo+6NPnNtKsMb+NkfoDfwrvzQxPXOwCo2OtEx1WQDH8fhNDBVWURUxuo8Cs92LT1o19TjLAzzwOMwxG0KhsCAIf/PEe2+fvN5i38yAAAAAElFTkSuQmCC",
};

export class DemoRooms {
	private lines: Line[] = [];
	private readonly working = new Set<string>();
	private approvalOpen = true;
	private questionOpen = true;
	private version = 0;
	private counter = 0;
	private readonly turns = new Map<string, Turn>();
	private queue: Array<{ id: string; agentId: string; sessionId: string; text: string; at: string }> = [];
	private stopped: Array<{ agentId: string; sessionId: string; turnId: string; reason: string | null; prompt: string | null }> = [];
	/** When Frontend's task started, for its work card. */
	private readonly taskStartedAt: number;
	private cards: Card[] = [];

	constructor(
		now: number,
		/** Tells the open screens something moved. */
		private readonly notify: () => void,
		private readonly later: (run: () => void, ms: number) => void,
	) {
		const ago = (minutes: number) => new Date(now - minutes * 60_000).toISOString();
		const line = (agentId: string, speaker: Line["speaker"], text: string, minutes: number, receipt: Line["receipt"] = null) => {
			const said: Line = { key: `demo-line-${this.lines.length}`, agentId, sessionId: THREAD, speaker, text, at: ago(minutes), receipt };
			this.lines.push(said);
			return said;
		};
		line("demo-rev", "person", "@Revisor olha o PR 18 do site", 60 * 26);
		const reviewed = line(
			"demo-rev",
			"agent",
			"Revisei o PR 18: o guia está claro. Um bloqueante — o link do passo 3 aponta para a página antiga. Deixei o comentário como rascunho.\n\n@Frontend pode corrigir o link do passo 3?",
			60 * 26 - 3,
			{ seconds: 71, tokens: 9100 },
		);
		reviewed.turnId = "demo-turn-rev";
		reviewed.steps = { seconds: 71, tools: 5, failures: 1, counts: { read: 2, search: 1, command: 2 } };
		reviewed.handoff = { to: "demo-front", toName: "Frontend", request: "@Frontend pode corrigir o link do passo 3?", state: "pending" };
		line(COORDINATOR, "person", "O botão de pagar some no iPhone SE. Arruma e me avisa.", 18);
		const routed = line(COORDINATOR, "agent", "É do Frontend: passo para ele e chamo o QA no fim.", 17, { seconds: 9, tokens: 1400 });
		routed.turnId = "demo-turn-coord";
		line("demo-front", "person", `↪ Coordenador → Frontend: ${TASK_TITLE}\n\nWhat Coordenador said in the team room:\nÉ do Frontend.`, 17);
		const opened = line("demo-front", "agent", "Abri a tarefa para isso; o rodapé fixo deve estar cobrindo a área segura.", 16, { seconds: 41, tokens: 6200 });
		opened.turnId = "demo-turn-front";
		opened.steps = { seconds: 41, tools: 6, failures: 0, counts: { read: 4, command: 1, edit: 1 } };
		opened.task = { delegationId: "demo-d1", workspaceId: "demo-w1", sessionId: "demo-s1", title: TASK_TITLE, state: "working", files: 2, additions: 14, deletions: 3 };
		const shown = line(
			"demo-front",
			"agent",
			"O rodapé fixo cobria o botão; com a área segura ele volta a aparecer.\n\n[Antes](/demo/prints/antes-iphone-se.png) · ![Depois](/demo/prints/depois-iphone-se.png)",
			5,
			{ seconds: 22, tokens: 3100 },
		);
		shown.turnId = "demo-turn-front-2";
		// It ended its turn with work to send: "Abrir PR?" under the task.
		shown.task = { delegationId: "demo-d3", workspaceId: "demo-w3", sessionId: "demo-s3", title: "Timeout do login", state: "turnEnded", files: 3, additions: 78, deletions: 14, project: "api-pagamentos" };
		line("demo-qa", "person", `↪ Frontend → QA: testa o botão de pagar\n\nPassed on automatically by DCC, chain step 1\nAnswer passed on: demo-turn-front`, 3);
		line("demo-back", "person", '[DCC] Delivered "corrigir-frete" (#41): merged.\n\nThis is DCC, not a message from the person.', 40);
		this.lines.sort((a, b) => a.at.localeCompare(b.at));
		this.lines.forEach((item, index) => {
			item.key = `demo-line-${index}`;
		});
		// Backend stopped: "Tentar de novo" sends the prompt again.
		this.stopped.push({ agentId: "demo-back", sessionId: "demo-live-demo-back", turnId: "demo-stop-1", reason: "a conta pediu login", prompt: "@Backend confere o webhook do frete" });
		this.taskStartedAt = now - 2 * 60_000;
		const card = (key: string, kind: string, minutes: number | null, fields: Record<string, unknown>) =>
			this.cards.push({
				key,
				kind,
				agentId: null,
				title: "",
				at: minutes === null ? null : ago(minutes),
				unread: false,
				trigger: null,
				verdict: null,
				workspaceId: null,
				sessionId: null,
				prId: null,
				actions: ["open"],
				...fields,
			});
		card("demo-card-done", "taskResult", 45, {
			agentId: "demo-back",
			title: "corrigir-frete",
			unread: true,
			trigger: "ciFailed",
			workspaceId: "demo-w4",
			sessionId: THREAD,
			actions: ["open", "delivery"],
		});
		card("demo-card-review", "prReview", 60 * 25, {
			agentId: "demo-rev",
			title: "site#18 · Guia de onboarding",
			unread: true,
			verdict: "approve",
			sessionId: THREAD,
			prId: "demo-pr-18",
		});
		card("demo-card-check", "checkIn", 50, {
			title: "Atualizar SDK de pagamentos",
			unread: true,
			sessionId: THREAD,
			checkIn: { kind: "reviewRequested", place: "loja-online #42", url: null, minutes: 20 },
		});
		card("demo-card-proposal", "agentProposal", 20, {
			agentId: COORDINATOR,
			title: "Docs",
			actions: ["create", "discard"],
			proposal: {
				id: "demo-proposal-docs",
				name: "Docs",
				role: "Mantém o README e o guia em dia com o que muda no código.",
				avatar: { color: "yellow", arms: 3, eyes: "round", shape: "cloud", accessory: "none" },
				projects: ["loja-online"],
				firstRequest: "Atualize o guia do checkout",
			},
		});
		card("demo-card-reply", "replyProposal", 10, {
			agentId: "demo-rev",
			title: "#suporte · thread da Ana",
			unread: true,
			actions: ["send", "discard"],
			reply: {
				id: "demo-reply",
				connector: "Slack",
				destination: "#suporte · thread da Ana",
				text: "Oi, Ana! O frete já está corrigido em produção desde ontem.",
				error: null,
			},
		});
	}

	/** 👍 / 👎 on an answer: kept on its line, as the desktop keeps it. */
	private react(body: unknown) {
		const input = (body ?? {}) as { lineKey?: unknown; reaction?: unknown };
		const line = this.lines.find((item) => item.key === input.lineKey);
		if (!line || line.speaker !== "agent") throw new ApiError(404, "conversation not found");
		line.reaction = input.reaction === "up" || input.reaction === "down" ? input.reaction : null;
		this.version += 1;
		this.notify();
		return { ok: true, reaction: line.reaction };
	}

	/** "Criar" / "Descartar" on a proposal, "Continuar mesmo assim" on a limit: the card goes. */
	private answerCard(match: (card: Card) => boolean) {
		const before = this.cards.length;
		this.cards = this.cards.filter((card) => !match(card));
		if (this.cards.length === before) throw new ApiError(404, "proposal not found");
		this.version += 1;
		this.notify();
		return { ok: true };
	}

	/** Ends the turns whose time is up: the answer, then the next message queued there. */
	private settle(now: number) {
		for (const [sessionId, turn] of [...this.turns]) {
			if (now - turn.startedAt < TURN_MS) continue;
			this.turns.delete(sessionId);
			this.say(turn.agentId, "agent", ANSWER, { seconds: Math.round(TURN_MS / 1000), tokens: 620 }, sessionId, turn.turnId);
			this.working.delete(turn.agentId);
			const next = this.queue.find((item) => item.sessionId === sessionId);
			if (next) {
				this.queue = this.queue.filter((item) => item !== next);
				this.say(next.agentId, "person", next.text);
				this.start(next.agentId, next.text);
			}
		}
	}

	private say(agentId: string, speaker: Line["speaker"], text: string, receipt: Line["receipt"] = null, sessionId = THREAD, turnId?: string) {
		this.counter += 1;
		const line: Line = { key: `demo-line-new-${this.counter}`, agentId, sessionId, speaker, text, at: new Date().toISOString(), receipt };
		if (speaker === "agent") {
			line.turnId = turnId ?? `demo-turn-${this.counter}`;
			line.steps = { seconds: receipt?.seconds ?? null, tools: 5, failures: 1, counts: { read: 1, search: 1, command: 2, edit: 1 } };
		}
		this.lines.push(line);
		this.version += 1;
	}

	/** `agentId` starts working; the phone hears of it, and of its end. */
	private start(agentId: string, prompt: string) {
		const sessionId = `demo-live-${agentId}`;
		this.counter += 1;
		this.turns.set(sessionId, { agentId, sessionId, turnId: `demo-turn-live-${this.counter}`, startedAt: Date.now(), prompt });
		this.working.add(agentId);
		this.version += 1;
		this.later(() => {
			this.settle(Date.now());
			this.notify();
		}, TURN_MS + 50);
	}

	/** An agent's turn at work, as the desktop serves it. */
	private liveOf(turn: Turn, now: number) {
		const elapsed = now - turn.startedAt;
		const steps = SCRIPT.filter((step) => step.at <= elapsed).map((step) => ({
			kind: step.kind,
			target: step.target,
			state: elapsed < step.end ? "running" : "done",
		}));
		const written = elapsed < WRITE_AT ? 0 : Math.ceil((ANSWER.length * (elapsed - WRITE_AT)) / (TURN_MS - WRITE_AT - 400));
		return {
			kind: "conversation",
			agentId: turn.agentId,
			sessionId: turn.sessionId,
			turnId: turn.turnId,
			startedAt: new Date(turn.startedAt).toISOString(),
			doing: steps.some((step) => step.state === "running") ? "tool" : steps.length === 0 ? "reading" : "thinking",
			steps,
			earlier: 0,
			text: ANSWER.slice(0, written),
		};
	}

	/** Frontend's task at work, its steps going round. */
	private taskLive(now: number) {
		const elapsed = (now - this.taskStartedAt) % (TURN_MS - 2000);
		const round = Math.floor((now - this.taskStartedAt) / (TURN_MS - 2000));
		return {
			kind: "task",
			agentId: "demo-front",
			sessionId: "demo-s1",
			turnId: "demo-task-turn",
			startedAt: new Date(this.taskStartedAt).toISOString(),
			doing: "tool",
			steps: SCRIPT.filter((step) => step.at <= elapsed).map((step) => ({ kind: step.kind, target: step.target, state: elapsed < step.end ? "running" : "done" })),
			earlier: Math.min(round, 1) * 2,
			task: { title: TASK_TITLE, workspaceId: "demo-w1", project: "loja-online" },
		};
	}

	/** A picture an answer here cites, as the computer's preview route serves it. */
	imageOf(sessionId: string, path: string): string | null {
		const cited = this.lines.some((said) => said.sessionId === sessionId && said.speaker === "agent" && said.text.includes(path));
		return cited ? (SHOTS[path] ?? null) : null;
	}

	private turnsRead(now: number) {
		return {
			live: [this.taskLive(now), ...[...this.turns.values()].map((turn) => this.liveOf(turn, now))],
			stopped: this.stopped
				.filter((stop) => !this.turns.has(stop.sessionId))
				.map((stop) => ({
					agentId: stop.agentId,
					sessionId: stop.sessionId,
					turnId: stop.turnId,
					reason: stop.reason,
					retry: stop.prompt ? { sessionId: stop.sessionId, prompt: stop.prompt, turnId: stop.turnId } : null,
				})),
			queued: this.queue,
			// QA's tests wait for a place under the limit of tasks at once.
			queuedTasks: [{ agentId: "demo-qa", delegationId: "demo-d-qa", title: "Testes do botão de pagar no Safari", at: new Date(now - 60_000).toISOString(), limit: 2 }],
		};
	}

	private snapshot(scope: string): string {
		return `demo-${scope}-${this.version}`;
	}

	private agents(now: number) {
		const said = this.lines.findLast((line) => line.speaker === "agent" && line.agentId === COORDINATOR) ?? null;
		return AGENTS.map((agent) => {
			const working = this.working.has(agent.id);
			const needsYou = (this.approvalOpen || this.questionOpen) && agent.id === "demo-qa";
			const task = agent.id === "demo-front";
			return {
				...agent,
				state: needsYou ? "needsYou" : working || task ? "working" : agent.id === "demo-rev" ? "watching" : "asleep",
				now: task ? { task: TASK_TITLE, startedAt: new Date(this.taskStartedAt).toISOString() } : { replying: working },
				said:
					agent.id === COORDINATOR && said
						? { text: "Frontend está no botão de pagar; QA quer saber os navegadores.", at: said.at }
						: null,
				conversationSessionId: THREAD,
				last: agent.id === "demo-back" ? { sessionId: THREAD, title: "corrigir-frete", at: new Date(now - 45 * 60_000).toISOString(), inConversation: false } : null,
			};
		});
	}

	private send(body: unknown) {
		const input = (body ?? {}) as { text?: unknown; sessionId?: unknown };
		const text = typeof input.text === "string" ? input.text.trim() : "";
		if (!text) throw new ApiError(400, "Mensagem vazia.");
		// "Tentar de novo": the stopped conversation, past the rule.
		const retried = this.stopped.find((stop) => stop.sessionId === input.sessionId);
		const called = AGENTS.find((agent) => text.toLowerCase().includes(`@${agent.name.toLowerCase()}`));
		const agent = AGENTS.find((a) => a.id === retried?.agentId) ?? called ?? AGENTS[0]!;
		if (retried) this.stopped = this.stopped.filter((stop) => stop !== retried);
		const sessionId = `demo-live-${agent.id}`;
		const reason = retried ? "continues" : called ? "mention" : "default";
		if (this.turns.has(sessionId)) {
			// At work: the message waits for its turn to end.
			this.counter += 1;
			const id = `demo-queued-${this.counter}`;
			this.queue.push({ id, agentId: agent.id, sessionId, text, at: new Date().toISOString() });
			this.version += 1;
			this.notify();
			return { agentId: agent.id, agentName: agent.name, reason, sessionId, room: null, queued: true, queuedId: id };
		}
		this.say(agent.id, "person", text);
		this.start(agent.id, text);
		this.notify();
		return { agentId: agent.id, agentName: agent.name, reason, sessionId, room: null, queued: false, queuedId: null };
	}

	/** "Passar a vez" or "Ignorar" under the Reviewer's answer. */
	private handoff(body: unknown) {
		const input = (body ?? {}) as { key?: unknown; action?: unknown };
		const line = this.lines.find((item) => item.key === input.key);
		if (!line?.handoff || line.handoff.state !== "pending") throw new ApiError(409, "roomNoHandoff");
		const to = AGENTS.find((agent) => agent.id === line.handoff!.to)!;
		if (input.action === "ignore") {
			delete line.handoff;
			this.version += 1;
			this.notify();
			return { ignored: true };
		}
		line.handoff = { ...line.handoff, state: "passed" };
		const from = nameOf(line.agentId);
		this.say(to.id, "person", `↪ ${from} → ${to.name}: ${line.handoff.request}\n\nWhat ${from} said in the team room:\n${line.text}`);
		this.start(to.id, line.handoff.request);
		this.notify();
		return { agentId: to.id, agentName: to.name, reason: "mention", sessionId: `demo-live-${to.id}`, room: null, queued: false };
	}

	/** "Parar": the turn ends where it is, and may be tried again. */
	private abort(sessionId: string) {
		const turn = this.turns.get(sessionId);
		if (!turn) throw new ApiError(409, "Nada rodando.");
		this.turns.delete(sessionId);
		this.working.delete(turn.agentId);
		this.stopped.push({ agentId: turn.agentId, sessionId, turnId: turn.turnId, reason: "Parado por você", prompt: turn.prompt });
		this.version += 1;
		this.notify();
		return { ok: true };
	}

	/** The answer to a team route, or `undefined` when the path is not one. */
	handle(method: string, url: URL, body: unknown): unknown {
		const path = url.pathname;
		const after = url.searchParams.get("after");
		const unchanged = (scope: string) => (after === this.snapshot(scope) ? { unchanged: true, snapshotId: after } : null);
		if (method === "GET" && path === "/api/v1/mobile/agents") {
			return unchanged("agents") ?? { snapshotId: this.snapshot("agents"), agents: this.agents(Date.now()) };
		}
		if (method === "GET" && path === "/api/v1/mobile/room") {
			const now = Date.now();
			this.settle(now);
			const turns = this.turnsRead(now);
			// While someone works the snapshot moves with the clock, as it does with what streams.
			const scope = `room-${Math.floor(now / 500)}`;
			const linesId = this.snapshot("lines");
			const held = url.searchParams.get("lines") === linesId;
			return (
				unchanged(scope) ?? {
					snapshotId: this.snapshot(scope),
					linesId,
					...(held ? { linesUnchanged: true } : { lines: this.lines }),
					...turns,
					approvals: this.approvalOpen
						? [{ sessionId: APPROVAL_SESSION, requestId: "demo-room-p1", agentId: "demo-qa", agentName: "QA", toolName: "Bash", summary: "npx playwright test checkout", mayAlwaysAllow: false }]
						: [],
					questions: this.questionOpen
						? [{ sessionId: QUESTION_SESSION, requestId: "demo-room-q1", agentId: "demo-qa", agentName: "QA", questions: QUESTION }]
						: [],
					working: [...new Set([...this.working, "demo-front"])],
					cards: this.cards,
				}
			);
		}
		if (method === "POST" && path === "/api/v1/mobile/room/reactions") return this.react(body);
		if (method === "POST" && path === "/api/v1/mobile/room/rules") {
			const rule = typeof (body as { body?: unknown })?.body === "string" ? (body as { body: string }).body.trim() : "";
			if (!rule) throw new ApiError(400, "Regra vazia.");
			return { ok: true, noteId: "demo-note" };
		}
		if (method === "POST" && path === "/api/v1/mobile/room/proposals") {
			const id = (body as { id?: unknown })?.id;
			return this.answerCard((card) => (card.proposal as { id?: unknown } | undefined)?.id === id);
		}
		if (method === "POST" && path === "/api/v1/mobile/room/replies") {
			const id = (body as { id?: unknown })?.id;
			return this.answerCard((card) => (card.reply as { id?: unknown } | undefined)?.id === id);
		}
		if (method === "POST" && path === "/api/v1/mobile/room/limit") {
			const agentId = (body as { agentId?: unknown })?.agentId;
			return this.answerCard((card) => card.kind === "limit" && card.agentId === agentId);
		}
		if (method === "POST" && path === "/api/v1/mobile/room/messages") return this.send(body);
		if (method === "POST" && path === "/api/v1/mobile/room/handoff") return this.handoff(body);
		if (method === "GET" && path === "/api/v1/mobile/room/steps") return { steps: STEPS, more: 0 };
		const abort = /^\/api\/v1\/sessions\/(demo-live-[^/]+)\/abort$/.exec(path);
		if (method === "POST" && abort) return this.abort(decodeURIComponent(abort[1]!));
		if (
			method === "POST" &&
			(path === `/api/v1/sessions/${APPROVAL_SESSION}/respond-permission` ||
				(path === "/api/v1/mobile/room/approvals/respond" && (body as { sessionId?: unknown })?.sessionId === APPROVAL_SESSION))
		) {
			if (!this.approvalOpen) throw new ApiError(409, "Já foi respondido em outro lugar.");
			this.approvalOpen = false;
			this.version += 1;
			this.notify();
			return { ok: true };
		}
		if (method === "POST" && path === `/api/v1/sessions/${QUESTION_SESSION}/respond-user-input`) {
			if (!this.questionOpen) throw new ApiError(409, "Já foi respondido em outro lugar.");
			this.questionOpen = false;
			const answers = Array.isArray((body as { answers?: unknown })?.answers)
				? (body as { answers: Array<{ answer?: unknown }> }).answers.map((a) => String(a.answer ?? "").replace(/\s*\(recommended\)/i, "")).filter(Boolean)
				: [];
			this.say("demo-qa", "agent", `Combinado: testo em ${answers.join(" · ") || "Chrome e Safari"} e aviso o Coordenador.`, { seconds: 6, tokens: 900 });
			this.notify();
			return { ok: true };
		}
		return undefined;
	}
}
