/**
 * A conversation without a project ("Sem projeto"): a task in a folder of its
 * own, under a project no list of projects shows. The project's id says what
 * it is (`dcc-core/src/domain/no_project.rs`).
 */
import type { MobileCatalog } from "./catalog.ts";
import { t } from "./labels.ts";

const CONVERSATION_PROJECT_PREFIX = "dcc-conversation-";

/** The home narrowed to the conversations, beside the projects' own keys. */
export const CONVERSATIONS_SCOPE = "conversations";

export function isConversation(projectId: string | null | undefined): boolean {
	return !!projectId && projectId.startsWith(CONVERSATION_PROJECT_PREFIX) && projectId.length > CONVERSATION_PROJECT_PREFIX.length;
}

/** `GET /api/v1/mobile/workspaces/:id/conversation`. */
export type ConversationFolder = {
	rootPath: string;
	projectId: string;
	files: number;
	/** What the project made of it is called until the person says otherwise. */
	suggestedName?: string | null;
	/** It has code, and the offer to make it a project was not answered. */
	offerProject: boolean;
};

/** The conversation's folder, or what is asked of it (`offer`, `project`). */
export function conversationPath(workspaceId: string, action?: "offer" | "project"): string {
	return `/api/v1/mobile/workspaces/${encodeURIComponent(workspaceId)}/conversation${action ? `/${action}` : ""}`;
}

/** Why this computer starts no conversation without a project, or null when it does. */
export function conversationUnavailableReason(place: MobileCatalog | null, onMachine: boolean): string | null {
	if (!place || place.conversations) return null;
	return onMachine
		? "Atualize o DCC desta máquina para conversar sem projeto nela"
		: "Atualize o DCC do computador para conversar sem projeto";
}

/** "1 rodando · 2 conversas" */
export function conversationsSummary(total: number, running: number): string {
	if (total === 0) return "nenhuma conversa ainda";
	const all = `${total} ${total === 1 ? "conversa" : "conversas"}`;
	return running > 0 ? `${running} rodando · ${all}` : all;
}

export const noProjectLabel = () => t("noProject.label");
