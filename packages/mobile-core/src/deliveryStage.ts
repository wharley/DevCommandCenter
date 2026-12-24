/**
 * Where a task is on its way to the base, as the phone's delivery sheet
 * shows it: the trail (Commit → Enviado → PR → Checks → Merge, the desktop's
 * delivery rail) and the one next step, with the words and actions for it.
 *
 * The PR path follows `resolveCommitMode`; without a PR the branch name never
 * decides anything (the desktop's name heuristics are for its button only).
 */
import type { DeliveryForge, DeliverySummary, PullRequest } from "./delivery.ts";

export type TrailStepId = "commit" | "push" | "pr" | "checks" | "merge";
export type TrailState = "done" | "now" | "failed" | "todo";
export type TrailStep = { id: TrailStepId; label: string; state: TrailState };

export type StageKind =
	| "behind"
	| "conflicts"
	| "commit"
	| "push"
	| "pr"
	| "clean"
	| "fix"
	| "checks"
	| "blocked"
	| "merge"
	| "merged"
	| "closed";

export type StageActionId =
	| "commit-and-push"
	| "commit"
	| "push"
	| "sync-and-push"
	| "sync-base"
	| "create-pr"
	| "fix-with-agent"
	| "open-pr"
	| "merge"
	| "complete";

export type StageTone = "wait" | "danger" | "ready";

export type DeliveryStage = {
	kind: StageKind;
	trail: TrailStep[];
	tone: StageTone;
	eyebrow: string;
	headline: string;
	note: string | null;
	primary: StageActionId | null;
	secondary: StageActionId | null;
};

const TRAIL: Array<[TrailStepId, string]> = [
	["commit", "Commit"],
	["push", "Enviado"],
	["pr", "PR"],
	["checks", "Checks"],
	["merge", "Merge"],
];

function plural(count: number, one: string, many: string): string {
	return `${count} ${count === 1 ? one : many}`;
}

function ciStatus(forge: DeliveryForge | null): "passed" | "failed" | "running" | null {
	const status = forge?.pipeline?.status.toLowerCase();
	if (!status) return null;
	if (status === "success" || status === "passed") return "passed";
	if (status === "failed" || status === "failure") return "failed";
	if (["running", "pending", "created", "in_progress", "queued"].includes(status)) return "running";
	return null;
}

/** The PR when it is this branch's (the forge can answer for another head). */
export function ownPullRequest(summary: DeliverySummary, forge: DeliveryForge | null): PullRequest | null {
	const pr = forge?.pullRequest ?? null;
	if (!pr?.state) return null;
	return !pr.headBranch || !summary.branch || pr.headBranch === summary.branch ? pr : null;
}

function prLabel(pr: PullRequest | null): string {
	return pr?.number ? `PR #${pr.number}` : "PR";
}

export function deliveryStage(summary: DeliverySummary, forge: DeliveryForge | null): DeliveryStage {
	const pr = ownPullRequest(summary, forge);
	const prState = pr?.state?.toLowerCase() ?? null;
	const ci = ciStatus(forge);
	const local = summary.changes.length;
	const ahead = summary.aheadOfRemoteCount;
	const base = summary.baseBranch || "base";
	const branch = summary.branch ?? "HEAD";
	const shipped = summary.branchChanges.length > 0 || pr !== null;
	const mergeState = pr?.mergeStateStatus?.toUpperCase() ?? "";
	const label = prLabel(pr);

	let stage: Omit<DeliveryStage, "trail">;
	if (summary.conflictCount > 0 || summary.mergeInProgress || (prState === "open" && pr?.mergeable === "CONFLICTING")) {
		stage = {
			kind: "conflicts",
			tone: "danger",
			eyebrow: "CONFLITO",
			headline: prState === "open" && summary.conflictCount === 0 ? `O ${label} está em conflito com a ${base}` : `Conflito com a ${base}`,
			note: "Resolva no computador: o celular não mexe em conflitos.",
			primary: pr?.url ? "open-pr" : null,
			secondary: null,
		};
	} else if (summary.pushFailure?.canSync) {
		stage = {
			kind: "behind",
			tone: "wait",
			eyebrow: "ATRÁS DO REMOTO",
			headline: `origin/${branch} tem commits novos`,
			note: "Traga o que está lá e envie de novo; se der conflito, a resolução fica no computador.",
			primary: "sync-and-push",
			secondary: null,
		};
	} else if (local > 0) {
		stage = {
			kind: "commit",
			tone: "wait",
			eyebrow: "PRÓXIMO PASSO · COMMIT",
			headline: `${plural(local, "arquivo", "arquivos")} esperando commit`,
			note: summary.beforePush.length > 0 ? `Antes de enviar roda ${summary.beforePush.join(", ")}` : null,
			primary: "commit-and-push",
			secondary: "commit",
		};
	} else if (ahead > 0) {
		stage = {
			kind: "push",
			tone: "wait",
			eyebrow: "PRÓXIMO PASSO · ENVIO",
			headline: `${plural(ahead, "commit esperando", "commits esperando")} envio`,
			note: `Vão para origin/${branch}.`,
			primary: "push",
			secondary: null,
		};
	} else if (prState === "merged") {
		stage = {
			kind: "merged",
			tone: "ready",
			eyebrow: "ENTREGUE",
			headline: `${label} mesclado na ${pr?.baseBranch || base}`,
			note: summary.workspaceState === "completed" ? "A tarefa foi concluída. A worktree fica no computador até você arquivar." : null,
			primary: summary.workspaceState === "completed" ? null : "complete",
			secondary: null,
		};
	} else if (prState === "closed") {
		stage = {
			kind: "closed",
			tone: "danger",
			eyebrow: "PR FECHADO",
			headline: `O ${label} foi fechado sem mesclar`,
			note: "Para reabrir, abra no GitHub.",
			primary: pr?.url ? "open-pr" : null,
			secondary: null,
		};
	} else if (prState === "open") {
		const jobs = forge?.pipeline?.failedJobs ?? [];
		if (ci === "failed") {
			stage = {
				kind: "fix",
				tone: "danger",
				eyebrow: "CHECKS FALHARAM",
				headline:
					jobs.length === 1 ? `${jobs[0]} falhou no ${label}` : jobs.length > 1 ? `${jobs.length} checks falharam no ${label}` : `O CI falhou no ${label}`,
				note: "O agente da tarefa recebe os checks que falharam e corrige na mesma branch; o PR atualiza sozinho.",
				primary: "fix-with-agent",
				secondary: pr?.url ? "open-pr" : null,
			};
		} else if (ci === "running") {
			stage = {
				kind: "checks",
				tone: "wait",
				eyebrow: "CHECKS RODANDO",
				headline: `O CI está rodando no ${label}`,
				note: "Quando passar, o PR fica pronto para mesclar.",
				primary: pr?.url ? "open-pr" : null,
				secondary: null,
			};
		} else if (mergeState === "BLOCKED" || mergeState === "DIRTY" || mergeState === "UNSTABLE") {
			stage = {
				kind: "blocked",
				tone: "wait",
				eyebrow: "PR BLOQUEADO",
				headline: `O ${label} ainda não pode ser mesclado`,
				note: "Falta aprovação ou alguma regra do repositório. Veja no GitHub.",
				primary: pr?.url ? "open-pr" : null,
				secondary: null,
			};
		} else {
			stage = {
				kind: "merge",
				tone: "ready",
				eyebrow: "PRONTO PARA MESCLAR",
				headline: ci === "passed" ? `Checks passaram no ${label}` : `${label} pronto para mesclar`,
				note: `Entra na ${pr?.baseBranch || base} pelo método padrão do repositório e a tarefa é concluída. Não dá para desfazer daqui.`,
				primary: "merge",
				secondary: pr?.url ? "open-pr" : null,
			};
		}
	} else if (summary.branchChanges.length > 0) {
		stage = {
			kind: "pr",
			tone: "wait",
			eyebrow: "PRÓXIMO PASSO · PULL REQUEST",
			headline: "Tudo enviado. Abrir o PR?",
			note: `${branch} → ${base} · ${plural(summary.branchChanges.length, "arquivo", "arquivos")}`,
			primary: "create-pr",
			secondary: null,
		};
	} else {
		stage = {
			kind: "clean",
			tone: "ready",
			eyebrow: "NADA PARA ENTREGAR",
			headline: `A branch está igual à ${base}`,
			note: "Quando o agente mudar algum arquivo, o commit aparece aqui.",
			primary: null,
			secondary: null,
		};
	}

	const committed = local === 0 && shipped;
	const pushed = committed && ahead === 0 && !summary.pushFailure?.canSync;
	const state: Record<TrailStepId, TrailState> = {
		commit: committed ? "done" : local > 0 ? "now" : "todo",
		push: pushed ? "done" : stage.kind === "push" || stage.kind === "behind" ? "now" : "todo",
		pr: pr ? "done" : stage.kind === "pr" ? "now" : "todo",
		checks:
			!pr || local > 0 || ahead > 0
				? "todo"
				: ci === "failed"
					? "failed"
					: ci === "passed" || prState === "merged" || stage.kind === "merge"
						? "done"
						: prState === "open"
							? "now"
							: "todo",
		merge: prState === "merged" ? "done" : stage.kind === "merge" ? "now" : "todo",
	};
	if (stage.kind === "conflicts") {
		const at: TrailStepId = pr ? "merge" : summary.conflictCount > 0 ? "commit" : "merge";
		state[at] = "failed";
	}
	return { ...stage, trail: TRAIL.map(([id, label]) => ({ id, label, state: state[id] })) };
}

export function stageActionLabel(id: StageActionId, draft = false): string {
	switch (id) {
		case "commit-and-push":
			return "Commitar e enviar";
		case "commit":
			return "Só commitar";
		case "push":
			return "Enviar";
		case "sync-and-push":
			return "Atualizar e enviar";
		case "sync-base":
			return "Atualizar com a base";
		case "create-pr":
			return draft ? "Criar rascunho" : "Criar PR";
		case "fix-with-agent":
			return "Corrigir com o agente";
		case "open-pr":
			return "Ver no GitHub";
		case "merge":
			return "Mesclar";
		case "complete":
			return "Concluir tarefa";
	}
}

/** What the task's agent is asked when the PR's checks fail. */
export function fixChecksPrompt(summary: DeliverySummary, forge: DeliveryForge | null, project: { name: string; path: string } | null = null): string {
	const pr = forge?.pullRequest ?? null;
	const jobs = forge?.pipeline?.failedJobs ?? [];
	const where = pr?.number ? `do PR #${pr.number}` : "do PR";
	const which = jobs.length > 0 ? ` (${jobs.join(", ")})` : "";
	const url = forge?.pipeline?.webUrl ? ` Log: ${forge.pipeline.webUrl}` : "";
	// The conversation runs in the task's first project: another one is named.
	const place = project ? `No projeto ${project.name} (${project.path}):\n\n` : "";
	return `${place}Os checks ${where} falharam${which}.${url} Veja o que quebrou, corrija na branch ${summary.branch ?? "da tarefa"} e envie de novo.`;
}
