import {
	conversationPath,
	isConversation,
	projectGroups,
	runScan,
	taskRequestBody,
	threadApprovalPolicy,
	triageGroups,
	type ConversationFolder,
	type FileSearchResult,
	type MobileCatalog,
	type TaskProgress,
} from "@dcc/mobile-core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DemoBackend } from "../src/backend/demo";
import { ApiError } from "../src/backend/types";
import { ThreadSync, type ThreadSnapshot } from "../src/screens/threadSync";

describe("demo mode", () => {
	beforeEach(() => vi.useFakeTimers());
	afterEach(() => vi.useRealTimers());

	it("fills every triage group", async () => {
		const demo = new DemoBackend();
		const scan = runScan((path) => demo.request("GET", path));
		await vi.advanceTimersByTimeAsync(1_000);
		const groups = triageGroups((await scan).scan);
		expect(groups.needsYou.map((p) => p.requestId).sort()).toEqual(["demo-p1", "demo-q1"]);
		expect(groups.running.map((s) => s.sessionId)).toEqual(["demo-s2"]);
		expect(groups.recent.length).toBeGreaterThan(0);
		demo.dispose();
	});

	it("talks without a project and turns the conversation into one", async () => {
		const demo = new DemoBackend();
		const ask = async <T>(method: string, path: string, body?: unknown) => {
			const answer = demo.request<T>(method, path, body);
			await vi.advanceTimersByTimeAsync(1_000);
			return answer;
		};
		const body = taskRequestBody({
			requestId: "talk-1",
			repositoryId: null,
			prompt: "Planilha de clientes",
			providerId: "claude",
			model: null,
			worktree: true,
			access: "auto",
		});
		await ask("POST", "/api/v1/mobile/tasks", body);
		await vi.advanceTimersByTimeAsync(20_000);
		const { workspaceId, sessionId } = await ask<TaskProgress>("GET", "/api/v1/mobile/tasks/talk-1");
		const row = async () =>
			(await ask<Array<{ sessionId: string; projectId: string | null }>>("GET", "/api/v1/sessions/search")).find((s) => s.sessionId === sessionId);
		expect(isConversation((await row())?.projectId)).toBe(true);

		const folder = await ask<ConversationFolder>("GET", conversationPath(workspaceId!));
		expect(folder).toMatchObject({ offerProject: true, suggestedName: "planilha-de-clientes" });
		await ask("POST", conversationPath(workspaceId!, "offer"));
		expect((await ask<ConversationFolder>("GET", conversationPath(workspaceId!))).offerProject).toBe(false);

		await ask("POST", conversationPath(workspaceId!, "project"), { name: "Clientes" });
		expect(isConversation((await row())?.projectId)).toBe(false);
		const catalog = await ask<MobileCatalog>("GET", "/api/v1/mobile/catalog");
		expect(catalog.repositories.map((r) => r.name)).toContain("Clientes");
		demo.dispose();
	});

	it("streams a turn, asks for permission, and answers 409 the second time", async () => {
		const demo = new DemoBackend();
		let snapshot: ThreadSnapshot | null = null;
		const sync = new ThreadSync(demo, "demo-s4", (next) => (snapshot = next));
		sync.start();
		await vi.advanceTimersByTimeAsync(1_000);
		const before = snapshot!.state.messages.length;

		const sent = demo.request("POST", "/api/v1/sessions/demo-s4/turns", { prompt: "rode os testes" });
		await vi.advanceTimersByTimeAsync(5_000);
		await sent;
		const permission = snapshot!.state.messages.find((m) => m.kind === "permission" && !m.resolved);
		expect(permission).toBeDefined();
		expect(snapshot!.state.messages.length).toBeGreaterThan(before);

		const requestId = permission!.kind === "permission" ? permission!.requestId : "";
		const allow = demo.request("POST", "/api/v1/sessions/demo-s4/respond-permission", { requestId, behavior: "allow" });
		await vi.advanceTimersByTimeAsync(10_000);
		await allow;
		const answer = [...snapshot!.state.messages].reverse().find((m) => m.kind === "assistant");
		expect(answer?.kind === "assistant" && answer.completed && answer.text).toMatch(/42 testes/);

		const again = demo.request("POST", "/api/v1/sessions/demo-s4/respond-permission", { requestId, behavior: "allow" });
		const caught = again.catch((e: unknown) => e);
		await vi.advanceTimersByTimeAsync(500);
		expect(await caught).toBeInstanceOf(ApiError);
		expect(((await caught) as ApiError).status).toBe(409);
		sync.stop();
		demo.dispose();
	});

	it("stops a running turn", async () => {
		const demo = new DemoBackend();
		let snapshot: ThreadSnapshot | null = null;
		const sync = new ThreadSync(demo, "demo-s2", (next) => (snapshot = next));
		sync.start();
		await vi.advanceTimersByTimeAsync(1_000);
		const abort = demo.request("POST", "/api/v1/sessions/demo-s2/abort", {});
		await vi.advanceTimersByTimeAsync(1_000);
		await abort;
		const answer = snapshot!.state.messages.find((m) => m.kind === "assistant");
		expect(answer?.kind === "assistant" && answer.aborted).toBe(true);
		sync.stop();
		demo.dispose();
	});

	it("lists a project with no workspace and creates a task in it", async () => {
		const demo = new DemoBackend();
		const read = <T,>(method: string, path: string, body?: unknown) => {
			const reply = demo.request<T>(method, path, body);
			reply.catch(() => {}); // Observed below; keeps the fake timers from reporting it unhandled.
			return vi.advanceTimersByTimeAsync(500).then(() => reply);
		};
		const catalog = await read<MobileCatalog>("GET", "/api/v1/mobile/catalog");
		const empty = projectGroups(catalog.repositories, (await read("GET", "/api/v1/combs")) as never, []).find((g) => g.combs.length === 0);
		expect(empty?.name).toBe("app-mobile");

		const body = taskRequestBody({
			requestId: "00000000-0000-4000-8000-000000000001",
			repositoryId: empty!.repositoryId!,
			prompt: "Crie a tela de login",
			providerId: "codex",
			model: "gpt-5.5-codex",
			worktree: false,
		});
		expect((await read<TaskProgress>("POST", "/api/v1/mobile/tasks", body)).state).toBe("creating");
		const done = await read<TaskProgress>("GET", `/api/v1/mobile/tasks/${body.requestId}`);
		expect(done).toMatchObject({ state: "started" });
		// Retrying the same creation answers the same outcome; a changed draft is refused.
		expect(await read<TaskProgress>("POST", "/api/v1/mobile/tasks", body)).toEqual(done);
		await expect(read("POST", "/api/v1/mobile/tasks", { ...body, prompt: "outra" })).rejects.toBeInstanceOf(ApiError);

		const sessions = await read<Array<{ sessionId: string; providerId: string; workspaceBranch: string }>>("GET", "/api/v1/sessions/search");
		expect(sessions[0]).toMatchObject({ sessionId: done.sessionId, providerId: "codex", workspaceBranch: "main" });
		const after = projectGroups(catalog.repositories, (await read("GET", "/api/v1/combs")) as never, []);
		expect(after.find((g) => g.name === "app-mobile")?.combs).toHaveLength(1);
		demo.dispose();
	});

	it("runs a full-access task without asking, and its continuation keeps the level", async () => {
		const demo = new DemoBackend();
		const read = <T,>(method: string, path: string, body?: unknown) => {
			const reply = demo.request<T>(method, path, body);
			reply.catch(() => {});
			return vi.advanceTimersByTimeAsync(500).then(() => reply);
		};
		const body = taskRequestBody({
			requestId: "00000000-0000-4000-8000-000000000002",
			repositoryId: "loja",
			prompt: "Rode os testes",
			providerId: "claude",
			model: null,
			worktree: true,
			access: "full_access",
		});
		await read("POST", "/api/v1/mobile/tasks", body);
		const done = await read<TaskProgress>("GET", `/api/v1/mobile/tasks/${body.requestId}`);
		let snapshot: ThreadSnapshot | null = null;
		const sync = new ThreadSync(demo, done.sessionId!, (next) => (snapshot = next));
		sync.start();
		await vi.advanceTimersByTimeAsync(8_000);
		const messages = () => snapshot!.state.messages;
		expect(messages().some((m) => m.kind === "permission")).toBe(false);
		expect(threadApprovalPolicy(messages())).toBe("full_access");

		// No level in the request: the session keeps full access.
		await read("POST", `/api/v1/sessions/${done.sessionId}/turns`, { prompt: "de novo" });
		await vi.advanceTimersByTimeAsync(8_000);
		expect(messages().some((m) => m.kind === "permission")).toBe(false);
		expect(messages().filter((m) => m.kind === "user").map((m) => m.kind === "user" && m.approvalPolicy)).toEqual([
			"full_access",
			"full_access",
		]);
		sync.stop();
		demo.dispose();
	});

	it("lists fictional tracked files for @, by id", async () => {
		const demo = new DemoBackend();
		const read = <T,>(path: string) => {
			const reply = demo.request<T>("GET", path);
			reply.catch(() => {});
			return vi.advanceTimersByTimeAsync(500).then(() => reply);
		};
		const byRepo = await read<FileSearchResult>("/api/v1/mobile/repositories/loja/files?q=gateway");
		expect(byRepo.files.map((f) => f.path)).toEqual(["src/checkout/gateway.test.ts", "src/checkout/gateway.ts"]);
		const byWorkspace = await read<FileSearchResult>("/api/v1/mobile/workspaces/demo-w3/files?q=login.ts");
		expect(byWorkspace.files.map((f) => f.path)).toEqual(["src/auth/login.ts"]);
		await expect(read("/api/v1/mobile/workspaces/..%2Fetc/files?q=")).rejects.toMatchObject({ status: 404 });
		demo.dispose();
	});
});
