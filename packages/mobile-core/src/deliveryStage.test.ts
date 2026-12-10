import { describe, expect, it } from "vitest";
import type { DeliveryForge, DeliverySummary } from "./delivery.ts";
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
const trail = (s: ReturnType<typeof deliveryStage>) => s.trail.map((t) => `${t.id}:${t.state}`).join(" ");

describe("deliveryStage", () => {
	it("walks commit, push and PR, and never reads the branch name", () => {
		const commit = deliveryStage(summary({ changes: [file, file] }), null);
		expect(commit.kind).toBe("commit");
		expect(commit.headline).toBe("2 arquivos esperando commit");
		expect([commit.primary, commit.secondary]).toEqual(["commit-and-push", "commit"]);
		expect(trail(commit)).toBe("commit:now push:todo pr:todo checks:todo merge:todo");

		const push = deliveryStage(summary({ branchChanges: [file], aheadOfRemoteCount: 1 }), null);
		expect(push.kind).toBe("push");
		expect(push.headline).toBe("1 commit esperando envio");
		expect(trail(push)).toBe("commit:done push:now pr:todo checks:todo merge:todo");

		const pr = deliveryStage(summary({ branchChanges: [file] }), forge(null));
		expect(pr.kind).toBe("pr");
		expect(trail(pr)).toBe("commit:done push:done pr:now checks:todo merge:todo");

		// "fix/login" made the desktop's button say "fix"; nothing to deliver is just clean.
		expect(deliveryStage(summary(), null).kind).toBe("clean");
	});

	it("turns failing checks into a fix for the agent, and passing ones into the merge", () => {
		const fix = deliveryStage(summary({ branchChanges: [file] }), forge("OPEN", "failed", ["lint"]));
		expect(fix.kind).toBe("fix");
		expect(fix.headline).toBe("lint falhou no PR #19");
		expect([fix.primary, fix.secondary]).toEqual(["fix-with-agent", "open-pr"]);
		expect(trail(fix)).toBe("commit:done push:done pr:done checks:failed merge:todo");

		const merge = deliveryStage(summary({ branchChanges: [file] }), forge("OPEN", "success"));
		expect(merge.kind).toBe("merge");
		expect(merge.headline).toBe("Checks passaram no PR #19");
		expect(trail(merge)).toBe("commit:done push:done pr:done checks:done merge:now");

		expect(deliveryStage(summary({ branchChanges: [file] }), forge("OPEN", "running")).kind).toBe("checks");
		const merged = deliveryStage(summary({ branchChanges: [file] }), forge("MERGED", "success"));
		expect([merged.kind, merged.primary]).toEqual(["merged", "complete"]);
		expect(trail(merged)).toBe("commit:done push:done pr:done checks:done merge:done");
	});

	it("puts new local work ahead of an open PR, and conflicts and a rejected push ahead of all", () => {
		const more = deliveryStage(summary({ changes: [file], branchChanges: [file] }), forge("OPEN", "failed", ["lint"]));
		expect(more.kind).toBe("commit");
		expect(trail(more)).toBe("commit:now push:todo pr:done checks:todo merge:todo");

		const conflicts = deliveryStage(summary({ changes: [file], conflictCount: 1 }), null);
		expect([conflicts.kind, conflicts.primary]).toEqual(["conflicts", null]);

		const behind = deliveryStage(
			summary({ branchChanges: [file], aheadOfRemoteCount: 1, pushFailure: { classification: "behind", target: null, canSync: true } }),
			null,
		);
		expect([behind.kind, behind.primary]).toEqual(["behind", "sync-and-push"]);
	});

	it("asks the agent with the PR and the checks that failed", () => {
		expect(fixChecksPrompt(summary(), forge("OPEN", "failed", ["lint", "test"]))).toBe(
			"Os checks do PR #19 falharam (lint, test). Veja o que quebrou, corrija na branch fix/login e envie de novo.",
		);
	});
});
