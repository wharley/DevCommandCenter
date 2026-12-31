import { describe, expect, it } from "vitest";
import { canProve, clipLength, plainCode, readTestRun, testFacts, testOrigin, testPath } from "./testRun.ts";
import { applyEvents, createThreadState, type RawSessionEvent, type SessionEventKind } from "./threadEvents.ts";
import { groupMessages } from "./timeline.ts";

const run = (phase: string, more: Record<string, unknown> = {}) => ({
	id: "test-1",
	phase,
	environment: "Local",
	url: "http://localhost:4100/entrar?token=x",
	command: "yarn dev",
	commit: "6d6a5c1f00",
	flows: [{ name: "Comprar com cupom", steps: 2, status: "pending", note: "" }],
	...more,
});

function thread(kinds: SessionEventKind[]) {
	const events: RawSessionEvent[] = kinds.map((kind, index) => ({
		eventId: `e${index}`,
		sessionId: "s",
		sequence: index + 1,
		occurredAt: "2026-12-31T10:00:00Z",
		kind,
	}));
	return applyEvents(createThreadState(), events);
}

const updated = (phase: string, more = {}): SessionEventKind => ({ type: "test_run_updated", turnId: "t1", run: run(phase, more) });
const started: SessionEventKind = { type: "turn_started", turnId: "t1", prompt: "faz" };
const edit: SessionEventKind = { type: "turn_tool_call_started", turnId: "t1", toolCallId: "c1", action: "Edit", file: "a.ts" };
const testOf = (state: ReturnType<typeof thread>) => state.messages.flatMap((m) => (m.kind === "test" ? [m] : []));

describe("an agent's test on the phone", () => {
	it("is one card, as its last record says", () => {
		const state = thread([started, updated("asking"), updated("running"), updated("needs_person", { code: "asked", needs: "Digite" })]);
		const [test, ...others] = testOf(state);
		expect(others).toHaveLength(0);
		expect(test?.run).toMatchObject({ phase: "needs_person", code: "asked", needs: "Digite" });
		expect(groupMessages(state.messages).map((item) => item.key)).toEqual(["user-t1", "test-test-1"]);
	});

	it("is outdated by an edit made after the result, and only by that", () => {
		expect(testOf(thread([started, updated("running"), edit, updated("passed")]))[0]?.outdated).toBe(false);
		const later = thread([started, updated("passed"), edit, updated("passed", { proof: { state: "waiting" } })]);
		const test = testOf(later)[0]!;
		expect(test.outdated).toBe(true);
		expect(canProve(test.run, test.outdated)).toBe(false);
	});

	it("ends with the turn that left it without a report", () => {
		const state = thread([started, updated("needs_person"), { type: "turn_completed", turnId: "t1" }]);
		expect(testOf(state)[0]?.run.phase).toBe("stopped");
		expect(testOf(thread([started, updated("passed"), { type: "turn_completed", turnId: "t1" }]))[0]?.run.phase).toBe("passed");
	});

	it("says where it runs, on a machine too, without the address's query", () => {
		const one = readTestRun(run("asking", { signIn: "ready", account: "Lojista" }))!;
		const facts = Object.fromEntries(testFacts(one, "VPS").map((fact) => [fact.name, fact.value]));
		expect(facts.Onde).toBe("Local · localhost:4100/entrar, em VPS");
		expect(facts["Vai rodar"]).toBe("yarn dev");
		expect(facts.Conta).toBe("Lojista · o DCC entra sozinho");
		expect(testOrigin(one, "VPS")).toBe("VPS · Local · commit 6d6a5c1");
	});

	it("reads the record of an older computer, and none without an id", () => {
		expect(readTestRun({ id: "test-2", phase: "passed" })).toMatchObject({ code: "none", shots: 0, proof: { state: "none" } });
		expect(readTestRun(null)).toBeNull();
	});

	it("takes a code as it is pasted", () => {
		expect(plainCode(" 123-456 ")).toBe("123456");
		expect(plainCode("1234567890123")).toHaveLength(10);
		expect(clipLength(82)).toBe("1:22");
		expect(testPath("s 1", "test-1", "code")).toBe("/api/v1/mobile/sessions/s%201/tests/test-1/code");
	});
});
