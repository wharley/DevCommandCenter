/** The demo's conversations without a project: where each is, and the project it becomes. */
import type { CatalogRepository, Comb, ConversationFolder } from "@dcc/mobile-core";
import { ApiError } from "./types";

/** The hidden project a demo conversation starts under, in a folder named after the request. */
export function demoConversationPlace(id: string, slug: string): CatalogRepository {
	const day = new Date().toISOString().slice(0, 10);
	return {
		id: `demo-conversation-${id}`,
		projectId: `dcc-conversation-${id}`,
		name: slug,
		rootPath: `/demo/.dcc/conversas/${day}-${slug}-${id}`,
		baseBranch: "main",
	};
}

export class DemoConversations {
	private readonly answered = new Set<string>();

	folder(comb: Comb, finished: boolean): ConversationFolder {
		return {
			rootPath: comb.projectPath ?? "",
			projectId: comb.projectId ?? "",
			files: finished ? 2 : 0,
			suggestedName: comb.projectName,
			offerProject: finished && !this.answered.has(comb.id),
		};
	}

	answer(comb: Comb): void {
		this.answered.add(comb.id);
	}

	/** The project it becomes, in the folder it has. */
	project(comb: Comb, name: string, running: boolean): CatalogRepository {
		if (running) throw new ApiError(409, "O agente está trabalhando.", { ok: false, error: { code: "conversation_busy" } });
		if (!name.trim()) throw new ApiError(400, "Dê um nome ao projeto.");
		const id = `demo-project-${comb.id}`;
		return { id, projectId: id, name: name.trim(), rootPath: comb.projectPath ?? "", baseBranch: "main" };
	}
}
