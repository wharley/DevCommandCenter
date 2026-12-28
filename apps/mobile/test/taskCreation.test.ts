import { taskRequestBody, type TaskProgress } from "@dcc/mobile-core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createTask } from "../src/backend/taskCreation";
import { ApiError, type Backend } from "../src/backend/types";

const body = taskRequestBody({
	requestId: "r1",
	repositoryId: "repo",
	prompt: "faça",
	providerId: "claude",
	model: null,
	worktree: true,
});

/** Answers each request with the next step; an `Error` is thrown. */
function backendWith(steps: Array<TaskProgress | Error>) {
	const calls: string[] = [];
	const backend = {
		request: async (method: string, path: string) => {
			calls.push(`${method} ${path}`);
			const step = steps.length > 1 ? steps.shift()! : steps[0]!;
			if (step instanceof Error) throw step;
			return step;
		},
	} as unknown as Backend;
	return { backend, calls };
}

async function settle<T>(promise: Promise<T>): Promise<T> {
	await vi.runAllTimersAsync();
	return promise;
}

describe("createTask", () => {
	beforeEach(() => void vi.useFakeTimers());
	afterEach(() => void vi.useRealTimers());

	it("follows the creation until the session exists, on the machine it was sent to", async () => {
		const { backend, calls } = backendWith([{ state: "creating" }, { state: "creating", workspaceId: "w" }, { state: "started", sessionId: "s" }]);
		expect(await settle(createTask(backend, { body, machineId: "vps" }))).toEqual({ kind: "started", sessionId: "s" });
		expect(calls).toEqual([
			"POST /api/v1/mobile/tasks?machineId=vps",
			"GET /api/v1/mobile/tasks/r1?machineId=vps",
			"GET /api/v1/mobile/tasks/r1?machineId=vps",
		]);
	});

	it("rides out a dropped connection, sending and following", async () => {
		const drop = () => new Error("Sem conexão.");
		const { backend } = backendWith([drop(), { state: "creating" }, drop(), drop(), { state: "started", sessionId: "s" }]);
		expect(await settle(createTask(backend, { body, machineId: null }))).toEqual({ kind: "started", sessionId: "s" });
	});

	it("says so when it never got through, and the same request can go again", async () => {
		const { backend, calls } = backendWith([new Error("Sem conexão.")]);
		expect(await settle(createTask(backend, { body, machineId: null }))).toEqual({ kind: "failed", error: "Sem conexão.", settled: false });
		expect(calls).toHaveLength(3);
	});

	it("does not insist when the computer answered no", async () => {
		const { backend, calls } = backendWith([new ApiError(404, "Repositório não encontrado no DCC.")]);
		expect(await settle(createTask(backend, { body, machineId: null }))).toMatchObject({ kind: "failed", settled: false });
		expect(calls).toHaveLength(1);
	});

	it("keeps the session of a creation whose first turn failed", async () => {
		const { backend } = backendWith([{ state: "failed", error: "Faça login", sessionId: "s" }]);
		expect(await settle(createTask(backend, { body, machineId: null }))).toEqual({
			kind: "failed",
			error: "Faça login",
			sessionId: "s",
			settled: true,
		});
	});

	it("tells the session as soon as it exists, once", async () => {
		const { backend } = backendWith([
			{ state: "creating" },
			{ state: "creating", sessionId: "s" },
			{ state: "creating", sessionId: "s" },
			{ state: "started", sessionId: "s" },
		]);
		const seen: string[] = [];
		await settle(createTask(backend, { body, machineId: null }, () => false, (id) => seen.push(id)));
		expect(seen).toEqual(["s"]);
	});

	it("gives up waiting without calling it settled", async () => {
		const { backend } = backendWith([{ state: "creating" }]);
		expect(await settle(createTask(backend, { body, machineId: null }))).toMatchObject({ kind: "failed", settled: false });
	});

	it("stops when the connection is gone", async () => {
		const { backend, calls } = backendWith([{ state: "creating" }]);
		expect(await settle(createTask(backend, { body, machineId: null }, () => true))).toBeNull();
		expect(calls).toHaveLength(1);
	});
});
