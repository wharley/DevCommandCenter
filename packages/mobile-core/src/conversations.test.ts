import { describe, expect, it } from "vitest";
import { projectGroups, taskRequestBody } from "./catalog.ts";
import { conversationPath, conversationUnavailableReason, conversationsSummary, isConversation } from "./conversations.ts";
import { createThreadState, applyEvents } from "./threadEvents.ts";
import { liveSessions, workspaceLabel, type Comb, type SessionSearchResult } from "./triage.ts";

const draft = { requestId: "r-1", prompt: "Comparar planos", providerId: "codex", model: null, worktree: true };
const place = (conversations?: boolean) => ({ providers: [], repositories: [], workspaces: [], conversations });

describe("a conversation without a project", () => {
	it("is known by its project's id", () => {
		expect(isConversation("dcc-conversation-c-1")).toBe(true);
		expect(isConversation("dcc-conversation-")).toBe(false);
		expect(isConversation("loja")).toBe(false);
		expect(isConversation(null)).toBe(false);
	});

	it("is asked for without a project or a worktree", () => {
		const body = taskRequestBody({ ...draft, repositoryId: null });
		expect(body).toMatchObject({ conversation: true, title: "Comparar planos" });
		expect(body).not.toHaveProperty("repositoryId");
		expect(body).not.toHaveProperty("isolationMode");
		expect(taskRequestBody({ ...draft, repositoryId: "loja" })).not.toHaveProperty("conversation");
	});

	it("needs a DCC that starts one", () => {
		expect(conversationUnavailableReason(place(true), true)).toBeNull();
		expect(conversationUnavailableReason(place(), true)).toContain("desta máquina");
		expect(conversationUnavailableReason(place(), false)).toContain("do computador");
	});

	it("is no project in the list, and its row says so", () => {
		const comb: Comb = {
			id: "w-1",
			name: "Comparar planos",
			branch: "main",
			projectId: "dcc-conversation-c-1",
			projectName: "2027-01-01-comparar-planos-4f2a9c1e",
			projectPath: "/home/w/.dcc/conversas/2027-01-01-comparar-planos-4f2a9c1e",
			worktreePath: null,
			status: "ready",
			lastOpenedAt: null,
		};
		expect(projectGroups([], [comb], [])).toEqual([]);
		const row = { workspaceName: "Comparar planos", workspaceBranch: "main", projectId: comb.projectId };
		expect(workspaceLabel(row)).toBe("Sem projeto");
		expect(workspaceLabel({ ...row, machine: "VPS Hostinger" })).toBe("Sem projeto · VPS Hostinger");
		expect(conversationsSummary(1, 0)).toBe("1 conversa");
		expect(conversationsSummary(3, 1)).toBe("1 rodando · 3 conversas");
	});

	it("leaves the list once concluded, unlike a project's task", () => {
		const session = (sessionId: string, projectId: string) =>
			({ sessionId, projectId, workspaceId: `w-${sessionId}`, archivedAt: null }) as SessionSearchResult;
		const comb = (id: string, status: string) => ({ id, status }) as Comb;
		const sessions = [session("a", "dcc-conversation-1"), session("b", "dcc-conversation-2"), session("c", "loja")];
		const combs = [comb("w-a", "completed"), comb("w-b", "ready"), comb("w-c", "completed")];
		expect(liveSessions(sessions, combs).map((s) => s.sessionId)).toEqual(["b", "c"]);
	});

	it("says in the thread which project it became", () => {
		const state = applyEvents(createThreadState(), [
			{ eventId: "e-1", sessionId: "s-1", sequence: 1, occurredAt: "2027-01-01T12:00:00Z", kind: { type: "conversation_became_project", name: "Loja" } },
		]);
		expect(state.messages).toEqual([
			{ kind: "system", id: "e-1", text: "Agora é o projeto Loja", project: "Loja", at: "2027-01-01T12:00:00Z" },
		]);
		expect(conversationPath("w 1", "project")).toBe("/api/v1/mobile/workspaces/w%201/conversation/project");
	});
});
