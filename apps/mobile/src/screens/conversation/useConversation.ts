/**
 * What the thread knows of a conversation without a project: its folder, read
 * each time the agent stops; whether to offer to make it a project; and what
 * the person does about it. The desktop's rules (`conversation/project_offer.rs`):
 * the offer comes one time, and going on talking answers it too.
 */
import { conversationPath, t, type ConversationFolder } from "@dcc/mobile-core";
import { useCallback, useEffect, useRef, useState } from "react";
import { conversationChanged } from "../../backend/conversationChanges";
import { ApiError, type Backend } from "../../backend/types";

const BUSY = "conversation_busy";

export type Conversation = {
	folder: ConversationFolder | null;
	offered: boolean;
	dismissOffer(): void;
	/** Resolves to why it did not become one, or null. */
	makeProject(name: string): Promise<string | null>;
	/** Resolves to why it could not, or null. */
	complete(): Promise<string | null>;
};

export function useConversation(
	backend: Backend,
	/** Null when the thread is of a project, or not known yet. */
	workspaceId: string | null,
	{ running, away }: { running: boolean; away: boolean },
): Conversation {
	const [folder, setFolder] = useState<ConversationFolder | null>(null);
	const [offered, setOffered] = useState(false);

	const dismissOffer = useCallback(() => {
		setOffered(false);
		// Kept there, so no screen offers it again; unheard, it is offered once more.
		if (workspaceId) void backend.request("POST", conversationPath(workspaceId, "offer")).catch(() => {});
	}, [backend, workspaceId]);

	useEffect(() => {
		setFolder(null);
		setOffered(false);
	}, [workspaceId]);

	useEffect(() => {
		if (!workspaceId || running || away) return;
		let cancelled = false;
		backend
			.request<ConversationFolder>("GET", conversationPath(workspaceId))
			.then((next) => {
				if (cancelled) return;
				setFolder(next);
				setOffered(next.offerProject);
			})
			.catch(() => {});
		return () => {
			cancelled = true;
		};
	}, [backend, workspaceId, running, away]);

	const shown = useRef(offered);
	shown.current = offered;
	useEffect(() => {
		if (running && shown.current) dismissOffer();
	}, [running, dismissOffer]);

	const makeProject = async (name: string) => {
		if (!workspaceId) return null;
		try {
			await backend.request("POST", conversationPath(workspaceId, "project"), { name: name.trim() }, { timeoutMs: 60_000 });
			conversationChanged();
			return null;
		} catch (error) {
			if (!(error instanceof ApiError)) return "O computador não respondeu. Tente de novo.";
			return isBusy(error) ? t("noProject.projectBusy") : "Não deu para transformar. A conversa está como antes; tente de novo.";
		}
	};

	const complete = async () => {
		if (!workspaceId) return null;
		try {
			await backend.request("POST", `/api/v1/mobile/workspaces/${encodeURIComponent(workspaceId)}/delivery/complete`, undefined, {
				timeoutMs: 180_000,
			});
			conversationChanged();
			return null;
		} catch {
			return "Não deu para concluir a conversa. Tente de novo.";
		}
	};

	return { folder, offered, dismissOffer, makeProject, complete };
}

function isBusy(error: ApiError): boolean {
	const body = error.body as { error?: { code?: unknown } } | null;
	return body?.error?.code === BUSY || error.message.includes(BUSY);
}
