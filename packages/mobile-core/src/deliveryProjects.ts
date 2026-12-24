/**
 * The projects of a multi-project task on the phone's delivery sheet: one
 * line each, and when the task is done (every project that changed is
 * merged). The words are the desktop's (`codeColumn.projects`).
 */
import type { DeliveryForge, DeliverySummary } from "./delivery.ts";
import { type DeliveryStage, deliveryStage, ownPullRequest } from "./deliveryStage.ts";

export type TaskProject = {
	workspaceId: string;
	projectId: string;
	name: string;
	icon: string | null;
	color: string | null;
	rootPath: string;
};

export type ProjectRead = { summary: DeliverySummary; forge: DeliveryForge | null };

/** `step`: the next step is the person's. */
export type ProjectTone = "step" | "danger" | "ready" | "quiet";

export type ProjectLine = { text: string; tone: ProjectTone; additions: number; deletions: number };

export function projectLine({ summary, forge }: ProjectRead): ProjectLine {
	const stage = deliveryStage(summary, forge);
	const pr = ownPullRequest(summary, forge);
	const label = pr?.number ? `PR #${pr.number}` : "PR";
	const local = summary.changes.length;
	const ahead = summary.aheadOfRemoteCount;
	const shown = local > 0 ? summary.changes : summary.branchChanges;
	const sum = (key: "insertions" | "deletions") => shown.reduce((total, change) => total + change[key], 0);
	const say = (text: string, tone: ProjectTone): ProjectLine => ({ text, tone, additions: sum("insertions"), deletions: sum("deletions") });
	switch (stage.kind) {
		case "conflicts":
			return say(pr ? `${label} · conflitos com a base` : "Conflitos com a base", "danger");
		case "behind":
			return say("O remoto tem commits novos", "step");
		case "commit":
			return say(`${local} ${local === 1 ? "arquivo" : "arquivos"} para commitar`, "step");
		case "push":
			return say(`${ahead} ${ahead === 1 ? "commit" : "commits"} para enviar`, "step");
		case "pr":
			return say("Falta abrir o PR", "step");
		case "clean":
			return say("Sem mudanças", "quiet");
		case "fix":
			return say(`${label} · checks falharam`, "danger");
		case "checks":
			return say(`${label} · checks rodando`, "quiet");
		case "blocked":
			return say(`${label} · bloqueado pelas regras do repositório`, "quiet");
		case "merge":
			return say(`${label} · pronto para mesclar`, "ready");
		case "merged":
			return say(`${label} · mesclado`, "ready");
		case "closed":
			return say(`${label} · fechado`, "quiet");
	}
}

/**
 * Nothing left to deliver in these projects: merged, or never changed. One
 * that could not be read, or whose forge did not answer, is waited for.
 */
export function projectsSettled(reads: Array<ProjectRead | undefined>): boolean {
	return reads.every((read) => {
		if (!read?.forge) return false;
		const kind = deliveryStage(read.summary, read.forge).kind;
		return kind === "merged" || kind === "clean";
	});
}

/** The step of one project while others still have work: merging it does not complete the task. */
export function stageAmongProjects(stage: DeliveryStage, othersSettled: boolean): DeliveryStage {
	if (othersSettled) return stage;
	const note = "A tarefa conclui quando os outros projetos forem mesclados.";
	if (stage.kind === "merged") return { ...stage, note, primary: null };
	if (stage.kind === "merge") return { ...stage, note };
	return stage;
}
