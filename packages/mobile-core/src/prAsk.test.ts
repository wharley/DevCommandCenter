import { describe, expect, it } from "vitest";
import type { DeliveryForge, DeliverySummary } from "./delivery.ts";
import { parsePrAnswers, prCards, type PrAnswers } from "./prAsk.ts";

const NOW = Date.parse("2026-12-15T15:00:00Z");
const minutesAgo = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString();

const summary = (over: Partial<DeliverySummary> = {}): DeliverySummary => ({
	workspaceId: "w1",
	workspaceState: "active",
	branch: "dcc/cupom",
	baseBranch: "main",
	changes: [{ path: "a.ts", status: "M", insertions: 4, deletions: 1, staged: false }],
	stagedCount: 0,
	branchChanges: [],
	aheadOfRemoteCount: 0,
	behindOfRemoteCount: 0,
	conflictCount: 0,
	mergeInProgress: false,
	changesToken: "t",
	commitMessage: "",
	beforePush: [],
	pushFailure: null,
	...over,
});

const forge = (state: string, over: Record<string, unknown> = {}): DeliveryForge => ({
	pullRequest: { number: 214, state, isDraft: false, headBranch: "dcc/cupom", baseBranch: "main", url: "https://x.dev/pr/214", ...over },
	pipeline: { status: "success", webUrl: null, failedJobs: [] },
	requestTitle: null,
});

const none: PrAnswers = { ship: null, merges: [], deliversItself: false };
const task = { state: "turnEnded" as const, files: 6, additions: 212, deletions: 18, project: "Checkout" };
const cards = (over: Partial<Parameters<typeof prCards>[0]> = {}) =>
	prCards({ task, reportedAt: minutesAgo(5), now: NOW, summary: summary(), forge: null, answers: none, ...over });

describe("the pull request cards (the desktop's pr_ask.rs)", () => {
	it("asks to open the pull request of a finished task with work, within the hour", () => {
		const { ship, merge } = cards();
		expect(ship).toMatchObject({ state: "pending", branch: "dcc/cupom", title: "Abrir PR de dcc/cupom em Checkout?" });
		expect(ship?.state === "pending" && ship.facts[0]).toBe("6 arquivos · +212 −18");
		expect(merge).toBeNull();
		expect(cards({ reportedAt: minutesAgo(90) }).ship).toBeNull();
		// "Perguntar de novo" lets it ask past the hour.
		expect(cards({ reportedAt: minutesAgo(90), answers: { ...none, ship: "askAgain" } }).ship?.state).toBe("pending");
	});

	it("asks nothing where a push would be wrong", () => {
		const cases: Array<[string, Partial<Parameters<typeof prCards>[0]>]> = [
			["at work", { task: { ...task, state: "working" } }],
			["stopped", { task: { ...task, state: "failed" } }],
			["delivered by itself", { answers: { ...none, deliversItself: true } }],
			["the base branch", { summary: summary({ branch: "main" }) }],
			["nothing to send", { summary: summary({ changes: [] }) }],
			["a conflict", { summary: summary({ conflictCount: 1 }) }],
		];
		for (const [why, over] of cases) expect(cards(over).ship, why).toBeNull();
	});

	it("asks for the merge of its open pull request and says what holds it", () => {
		const ready = cards({ summary: summary({ changes: [] }), forge: forge("OPEN") });
		expect(ready.ship).toBeNull();
		expect(ready.merge).toMatchObject({ state: "pending", number: 214, title: "Fazer merge do PR #214 em main?", held: null });
		const running = cards({ summary: summary({ changes: [] }), forge: { ...forge("OPEN"), pipeline: { status: "running", webUrl: null, failedJobs: [] } } });
		expect(running.merge?.state === "pending" && running.merge.held).toContain("O CI está rodando no PR #214");
		expect(cards({ forge: forge("OPEN", { isDraft: true }) }).merge).toBeNull();
		expect(cards({ forge: forge("MERGED") }).merge).toBeNull();
		// A merge or a conflict under way here is the person's to settle first.
		expect(cards({ summary: summary({ changes: [], mergeInProgress: true }), forge: forge("OPEN") }).merge).toBeNull();
		// Another branch's pull request is not the task's: it asks to open its own.
		expect(cards({ forge: forge("OPEN", { headBranch: "dcc/outra" }) }).ship?.state).toBe("pending");
	});

	it("turns an answered card into its line, on either screen", () => {
		const opened = cards({ forge: forge("OPEN"), summary: summary({ changes: [] }), answers: { ...none, ship: "opened" } });
		expect(opened.ship).toMatchObject({ state: "opened", said: "✓ Agora · PR #214 aberto, ligado à tarefa", url: "https://x.dev/pr/214" });
		expect(cards({ answers: { ...none, ship: "notNow" } }).ship?.state).toBe("notNow");
		const later = cards({ forge: forge("OPEN"), answers: parsePrAnswers({ ship: "opened", merges: [{ number: 214, answer: "notNow" }] }) });
		expect(later.merge).toMatchObject({ state: "answered", said: "Agora não · o merge fica em Pull Requests" });
		// Long past the hour an answered card still says what was done.
		expect(cards({ reportedAt: minutesAgo(600), forge: forge("MERGED"), answers: parsePrAnswers({ merges: [{ number: 214, answer: "merged" }] }) }).merge?.state).toBe("answered");
	});

	it("reads the desktop's answers and ignores what it does not know", () => {
		expect(parsePrAnswers({ ship: "talvez", merges: [{ number: "x" }], deliversItself: true })).toEqual({ ship: null, merges: [], deliversItself: true });
		expect(parsePrAnswers(null)).toEqual(none);
	});
});
