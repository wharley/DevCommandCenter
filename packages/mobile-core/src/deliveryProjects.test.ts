import { describe, expect, it } from "vitest";
import type { DeliveryForge, DeliverySummary } from "./delivery.ts";
import { projectLine, projectsSettled, stageAmongProjects } from "./deliveryProjects.ts";
import { deliveryStage, fixChecksPrompt } from "./deliveryStage.ts";

const file = { path: "a.ts", status: "M", insertions: 3, deletions: 1, staged: false };
const summary = (extra: Partial<DeliverySummary> = {}): DeliverySummary => ({
	workspaceId: "w",
	workspaceState: "ready",
	branch: "fix/login",
	baseBranch: "main",
	changes: [],
	stagedCount: 0,
	branchChanges: [],
	aheadOfRemoteCount: 0,
	behindOfRemoteCount: 0,
	conflictCount: 0,
	mergeInProgress: false,
	changesToken: "t",
	commitMessage: "fix: login",
	beforePush: [],
	pushFailure: null,
	...extra,
});
const forge = (state: string | null, pipeline: string | null = null, failedJobs: string[] = []): DeliveryForge => ({
	pullRequest: state ? { number: 19, state, headBranch: "fix/login", url: "https://x/pull/19", mergeStateStatus: "CLEAN" } : null,
	pipeline: pipeline ? { status: pipeline, webUrl: null, failedJobs } : null,
	requestTitle: null,
});

describe("the projects of a task", () => {
	it("says in one line where each one is", () => {
		const line = (s: DeliverySummary, f: DeliveryForge | null) => projectLine({ summary: s, forge: f });
		expect(line(summary({ changes: [file] }), forge(null))).toEqual({ text: "1 arquivo para commitar", tone: "step", additions: 3, deletions: 1 });
		expect(line(summary({ aheadOfRemoteCount: 2, branchChanges: [file] }), forge(null)).text).toBe("2 commits para enviar");
		expect(line(summary({ branchChanges: [file] }), forge("OPEN", "running"))).toMatchObject({ text: "PR #19 · checks rodando", tone: "quiet" });
		expect(line(summary({ branchChanges: [file] }), forge("OPEN", "failed")).tone).toBe("danger");
		expect(line(summary({ branchChanges: [file] }), forge("MERGED"))).toMatchObject({ text: "PR #19 · mesclado", tone: "ready" });
		expect(line(summary(), forge(null))).toMatchObject({ text: "Sem mudanças", tone: "quiet" });
	});

	it("the task waits for every project that changed", () => {
		const merged = { summary: summary({ branchChanges: [file] }), forge: forge("MERGED") };
		const idle = { summary: summary(), forge: forge(null) };
		const open = { summary: summary({ branchChanges: [file] }), forge: forge("OPEN") };
		expect(projectsSettled([merged, idle])).toBe(true);
		expect(projectsSettled([merged, open])).toBe(false);
		// Not read, or GitHub did not answer: unknown is not done.
		expect(projectsSettled([merged, undefined])).toBe(false);
		expect(projectsSettled([{ summary: summary(), forge: null }])).toBe(false);
	});

	it("merging one of them does not offer to complete the task", () => {
		const stage = deliveryStage(summary({ branchChanges: [file] }), forge("MERGED"));
		expect(stage.primary).toBe("complete");
		expect(stageAmongProjects(stage, false).primary).toBeNull();
		expect(stageAmongProjects(stage, true).primary).toBe("complete");
	});

	it("names the project the agent has to fix", () => {
		const text = fixChecksPrompt(summary(), forge("OPEN", "failed", ["lint"]), { name: "loja-web", path: "/p/loja-web" });
		expect(text.startsWith("No projeto loja-web (/p/loja-web):\n\nOs checks do PR #19 falharam (lint).")).toBe(true);
	});
});
