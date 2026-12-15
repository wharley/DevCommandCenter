/**
 * The pull request cards under a task of the team's conversation, as the
 * desktop asks them (`pr_ask.rs`, `room_pr_ask_view.rs`; Synara's
 * `taskPullRequest.ts`): "Abrir PR de <branch> em <projeto>?" once a task
 * an agent opened ended its turn with work to send, and "Fazer merge do PR
 * #N em <base>?" once that pull request is open and not a draft. Only
 * within an hour of the answer that reported it (or after "Perguntar de
 * novo"), never with a merge or a conflict under way, never for the base
 * branch, and no "Abrir PR?" when the agent delivers by itself. The
 * person's answers are the desktop's (`GET /api/v1/mobile/workspaces/:id/pr-ask`);
 * whether the merge may go now is the delivery's own reading
 * (`deliveryStage`). Nothing here pushes, opens or merges.
 */
import type { DeliveryForge, DeliverySummary } from "./delivery.ts";
import { deliveryStage, ownPullRequest } from "./deliveryStage.ts";
import { t } from "./labels.ts";
import type { RoomTask } from "./teamRoom.ts";

/** A task's turn that ended longer ago than this is history: no card asks. */
export const ASK_WINDOW_MS = 60 * 60 * 1000;

export type PrAnswer = "notNow" | "opened" | "merged" | "askAgain";

/** What the desktop holds of the person's answers about a task. */
export type PrAnswers = {
	ship: PrAnswer | null;
	merges: Array<{ number: number; answer: PrAnswer }>;
	deliversItself: boolean;
};

const ANSWERS: PrAnswer[] = ["notNow", "opened", "merged", "askAgain"];

function answerOf(value: unknown): PrAnswer | null {
	return ANSWERS.includes(value as PrAnswer) ? (value as PrAnswer) : null;
}

export function parsePrAnswers(raw: unknown): PrAnswers {
	const value = raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
	const merges = Array.isArray(value.merges)
		? value.merges.flatMap((item) => {
				const merge = item && typeof item === "object" ? (item as Record<string, unknown>) : {};
				const answer = answerOf(merge.answer);
				return typeof merge.number === "number" && answer ? [{ number: merge.number, answer }] : [];
			})
		: [];
	return { ship: answerOf(value.ship), merges, deliversItself: value.deliversItself === true };
}

export type ShipCard =
	| { state: "pending"; branch: string; title: string; facts: string[] }
	| { state: "notNow"; branch: string; title: string }
	| { state: "opened"; branch: string; title: string; said: string; url: string | null };

export type MergeCard =
	| { state: "pending"; number: number; base: string; title: string; facts: string[]; held: string | null }
	| { state: "answered"; number: number; base: string; title: string; said: string };

export type PrCards = { ship: ShipCard | null; merge: MergeCard | null };

/** The task's cards now, from its delivery and the person's answers. */
export function prCards(input: {
	task: Pick<RoomTask, "state" | "files" | "additions" | "deletions" | "project">;
	/** When the answer that reported the task came. */
	reportedAt: string;
	now: number;
	summary: DeliverySummary;
	forge: DeliveryForge | null;
	answers: PrAnswers;
}): PrCards {
	const { task, summary, forge, answers } = input;
	const branch = (summary.branch ?? "").trim();
	const base = summary.baseBranch.trim();
	const project = task.project ?? "";
	const shipTitle = t("agents.prAsk.ship.title", { branch, project });
	const pr = ownPullRequest(summary, forge);
	const asked = answers.ship === "askAgain";
	const ended = Date.parse(input.reportedAt);
	const recent = asked || (Number.isFinite(ended) && input.now - ended <= ASK_WINDOW_MS);
	const settled = task.state === "turnEnded" || task.state === "closed";
	const busy = summary.conflictCount > 0 || summary.mergeInProgress;
	const may = settled && recent && !busy;
	const hasWork = summary.changes.length > 0 || summary.aheadOfRemoteCount > 0 || summary.branchChanges.length > 0;

	let ship: ShipCard | null = null;
	if (answers.ship === "opened") {
		ship = {
			state: "opened",
			branch,
			title: shipTitle,
			said: pr?.number ? t("agents.prAsk.ship.opened", { number: pr.number }) : t("agents.prAsk.ship.sent"),
			url: pr?.url ?? null,
		};
	} else if (answers.ship === "notNow" && !pr) {
		ship = { state: "notNow", branch, title: shipTitle };
	} else if (may && !pr && !answers.deliversItself && hasWork && branch && branch !== base) {
		ship = {
			state: "pending",
			branch,
			title: shipTitle,
			facts: [t("agents.prAsk.ship.files", { count: task.files, additions: task.additions, deletions: task.deletions }), t("agents.prAsk.ship.nothingSent")],
		};
	}

	let merge: MergeCard | null = null;
	if (pr?.number) {
		const prBase = pr.baseBranch || base;
		const title = t("agents.prAsk.merge.title", { number: pr.number, base: prBase });
		const answered = answers.merges.find((item) => item.number === pr.number)?.answer;
		const open = pr.state?.toLowerCase() === "open";
		if (answered === "merged" || answered === "notNow") {
			merge = {
				state: "answered",
				number: pr.number,
				base: prBase,
				title,
				said: answered === "merged" ? t("agents.prAsk.merge.merged", { number: pr.number, base: prBase }) : t("agents.prAsk.merge.later"),
			};
		} else if (may && open && !pr.isDraft) {
			// Checks, approvals or GitHub's conflict hold it: the stage says which.
			const stage = deliveryStage(summary, forge);
			const ready = stage.kind === "merge";
			merge = {
				state: "pending",
				number: pr.number,
				base: prBase,
				title,
				facts: ready ? [stage.headline, t("agents.prAsk.merge.clean", { base: prBase })] : [],
				held: ready ? null : stage.note ? `${stage.headline}. ${stage.note}` : stage.headline,
			};
		}
	}
	return { ship, merge };
}
