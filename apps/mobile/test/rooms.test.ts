import {
	arrangeTeam,
	liveLabel,
	liveSeconds,
	parseResidentAgents,
	parseRoom,
	parseRoomSent,
	parseRoomSteps,
	recommendedOption,
	roomCardText,
	roomItems,
	roomTriggerLabel,
	roomVerdictLabel,
	systemLine,
	systemLineText,
	teamLine,
} from "@dcc/mobile-core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DemoBackend } from "../src/backend/demo";

/** A request to the demo, which answers after its own short delay. */
async function call(demo: DemoBackend, method: string, path: string, body?: unknown): Promise<unknown> {
	const answer = demo.request(method, path, body);
	await vi.advanceTimersByTimeAsync(120);
	return answer;
}

async function room(demo: DemoBackend, query = "") {
	const read = parseRoom(await call(demo, "GET", `/api/v1/mobile/room${query}`), null);
	if (!read || read.unchanged) throw new Error("no room");
	return read;
}

describe("the demo team", () => {
	beforeEach(() => vi.useFakeTimers());
	afterEach(() => vi.useRealTimers());

	it("heads the team with the Coordinator, says what each one does and who needs you", async () => {
		const demo = new DemoBackend();
		const read = parseResidentAgents(await call(demo, "GET", "/api/v1/mobile/agents"), null);
		if (!read || read.unchanged) throw new Error("no team");
		const order = arrangeTeam(read.agents).map(({ agent, place }) => `${agent.name}:${place}`);
		expect(order).toEqual(["Coordenador:coordinator", "QA:needsYou", "Frontend:team", "Revisor:team", "Backend:team"]);
		const coordinator = read.agents.find((agent) => agent.preset === "guide")!;
		expect(coordinator.avatar.color).toBe("ink");
		expect(coordinator.said?.text).toContain("QA quer saber os navegadores");
		const front = read.agents.find((agent) => agent.name === "Frontend")!;
		expect(front.now?.task).toBe("Botão de pagar some no iPhone SE");
		expect(teamLine(read.agents.find((agent) => agent.name === "QA")!, Date.now())).toEqual({ text: "Precisa de você", tone: "urgent", time: "agora" });
		demo.dispose();
	});

	it("shows an agent at work live, queues what comes meanwhile and answers in turn", async () => {
		const demo = new DemoBackend();
		// No one called: the Coordinator takes it.
		const sent = parseRoomSent(await call(demo, "POST", "/api/v1/mobile/room/messages", { text: "olha o cache" }));
		expect(sent?.agentName).toBe("Coordenador");
		expect(sent?.queued).toBe(false);
		await vi.advanceTimersByTimeAsync(2_000);
		let read = await room(demo);
		const live = read.live.find((turn) => turn.agentId === "demo-coord");
		expect(live?.kind).toBe("conversation");
		expect(liveLabel(live!, liveSeconds(live!, Date.now()))).toBe("Buscando safe-area-inset-bottom");
		// Only the turns moved: the lines held are not sent again.
		const again = await room(demo, `?lines=${read.linesId}`);
		expect(again.linesUnchanged).toBe(true);
		const queued = parseRoomSent(await call(demo, "POST", "/api/v1/mobile/room/messages", { text: "e o deploy?" }));
		expect(queued?.queued).toBe(true);
		read = await room(demo);
		expect(read.queued.map((item) => item.text)).toEqual(["e o deploy?"]);
		await vi.advanceTimersByTimeAsync(5_000);
		read = await room(demo);
		expect(read.live.find((turn) => turn.agentId === "demo-coord")?.text.length).toBeGreaterThan(0);
		await vi.advanceTimersByTimeAsync(2_000);
		read = await room(demo);
		// The answer came, and the queued message went in its turn.
		expect(read.queued).toEqual([]);
		expect(read.lines.at(-1)?.text).toBe("e o deploy?");
		expect(read.live.some((turn) => turn.agentId === "demo-coord")).toBe(true);
		demo.dispose();
	});

	it("reads passes as quiet lines, runs the task as a work card and answers a question with a tap", async () => {
		const demo = new DemoBackend();
		let read = await room(demo);
		const quiet = read.lines.flatMap((line) => {
			const system = line.speaker === "person" ? systemLine(line.text) : null;
			return system ? [systemLineText(system)] : [];
		});
		expect(quiet).toEqual([
			{ name: "", text: "Entrega · corrigir-frete · mesclado" },
			{ name: "Frontend", text: "foi chamado por Coordenador" },
			{ name: "QA", text: "foi chamado por Frontend · automático" },
		]);
		expect(read.live.find((turn) => turn.kind === "task")?.task?.title).toBe("Botão de pagar some no iPhone SE");
		const question = read.questions[0]!;
		const options = question.questions[0]!.options;
		const pick = options[recommendedOption(options)!]!.label;
		await call(demo, "POST", `/api/v1/sessions/${question.sessionId}/respond-user-input`, {
			requestId: question.requestId,
			answers: [{ question: question.questions[0]!.question, answer: pick }],
		});
		read = await room(demo);
		expect(read.questions).toEqual([]);
		expect(read.lines.at(-1)?.text).toBe("Combinado: testo em Chrome e Safari e aviso o Coordenador.");
		demo.dispose();
	});

	it("stops a turn, tries it again, passes the turn and lists an answer's steps", async () => {
		const demo = new DemoBackend();
		let read = await room(demo);
		// Backend stopped before: "Tentar de novo" is there.
		expect(read.stopped.find((item) => item.agentId === "demo-back")?.retry).not.toBeNull();
		await call(demo, "POST", "/api/v1/mobile/room/messages", { text: "@QA o que falta?" });
		read = await room(demo);
		const turn = read.live.find((item) => item.agentId === "demo-qa")!;
		await call(demo, "POST", `/api/v1/sessions/${turn.sessionId}/abort`, { sessionId: turn.sessionId });
		read = await room(demo);
		const stopped = read.stopped.find((item) => item.agentId === "demo-qa")!;
		expect(stopped.retry?.prompt).toBe("@QA o que falta?");
		await call(demo, "POST", "/api/v1/mobile/room/messages", {
			text: stopped.retry!.prompt,
			sessionId: stopped.retry!.sessionId,
			retryOf: stopped.retry!.turnId,
		});
		read = await room(demo);
		expect(read.stopped.some((item) => item.agentId === "demo-qa")).toBe(false);
		expect(read.live.some((item) => item.agentId === "demo-qa")).toBe(true);
		const suggests = read.lines.find((line) => line.handoff?.state === "pending")!;
		expect(suggests.handoff?.toName).toBe("Frontend");
		await call(demo, "POST", "/api/v1/mobile/room/handoff", { key: suggests.key, action: "pass" });
		read = await room(demo);
		expect(read.lines.find((line) => line.key === suggests.key)?.handoff?.state).toBe("passed");
		expect(systemLineText(systemLine(read.lines.at(-1)!.text)!)).toEqual({ name: "Frontend", text: "foi chamado por Revisor" });
		const steps = parseRoomSteps(await call(demo, "GET", `/api/v1/mobile/room/steps?sessionId=${suggests.sessionId}&turn=${suggests.turnId}`));
		expect(steps?.steps.length).toBeGreaterThan(0);
		demo.dispose();
	});

	it("shows the desktop's cards, answers a proposal and keeps a reaction", async () => {
		const demo = new DemoBackend();
		let read = await room(demo);
		expect(read.cards.map((card) => card.kind)).toEqual(["taskResult", "prReview", "checkIn", "agentProposal", "replyProposal"]);
		const review = read.cards.find((card) => card.kind === "prReview")!;
		expect(roomVerdictLabel(review.verdict!)).toBe("Pode aprovar");
		const done = read.cards.find((card) => card.kind === "taskResult")!;
		expect(roomCardText(done, "Backend")).toBe("Backend terminou em corrigir-frete");
		expect(roomTriggerLabel(done.trigger)).toBe("Gatilho · CI falhou");
		// In time order among the lines, the proposal after them all.
		const last = roomItems(read.lines, new Date(), read.cards).at(-1);
		expect(last?.type === "card" ? last.card.kind : null).toBe("agentProposal");
		const proposal = read.cards.find((card) => card.kind === "agentProposal")!;
		await call(demo, "POST", "/api/v1/mobile/room/proposals", { kind: "agent", id: proposal.proposal!.id, agentId: proposal.agentId, action: "discard" });
		read = await room(demo);
		expect(read.cards.some((card) => card.kind === "agentProposal")).toBe(false);
		// A reply an agent proposed waits at its time; "Enviar" takes it away.
		const reply = read.cards.find((card) => card.kind === "replyProposal")!;
		expect(reply.unread && reply.reply?.connector).toBe("Slack");
		await call(demo, "POST", "/api/v1/mobile/room/replies", { id: reply.reply!.id, action: "send" });
		read = await room(demo);
		expect(read.cards.some((card) => card.kind === "replyProposal")).toBe(false);
		// 👎 on the Reviewer's answer stays, and a rule is kept.
		const answer = read.lines.find((line) => line.speaker === "agent")!;
		await call(demo, "POST", "/api/v1/mobile/room/reactions", { sessionId: answer.sessionId, lineKey: answer.key, reaction: "down" });
		read = await room(demo);
		expect(read.lines.find((line) => line.key === answer.key)?.reaction).toBe("down");
		expect(await call(demo, "POST", "/api/v1/mobile/room/rules", { agentId: answer.agentId, body: "sempre cite o PR" })).toMatchObject({ ok: true });
		demo.dispose();
	});
});
