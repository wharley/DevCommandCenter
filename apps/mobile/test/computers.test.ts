import { toBase64Url, utf8 } from "@dcc/remote-protocol";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { forDisk, listAge } from "../src/backend/computerLists";
import { targetOf } from "../src/backend/computerRoutes";
import { ComputersBackend, MACHINES_PATH, type ComputerStore, type MachineAddress } from "../src/backend/computers";
import { RemoteBackend, type ChannelClient } from "../src/backend/remote";
import type { StreamEvent } from "../src/backend/types";

type Answer = { status: number; body: unknown };

/** A computer on the relay: it can be off, come back, and hears what it is asked. */
class Computer {
	on = true;
	asked: string[] = [];
	streams: string[] = [];
	answers: Record<string, unknown> = {};
	respond: ((method: string, path: string) => Answer | null) | null = null;
	refuse: number | null = null;
	private drops = new Set<(code: number) => void>();
	private listeners = new Set<(event: StreamEvent) => void>();

	link(): RemoteBackend {
		return new RemoteBackend({ random: () => 1, connect: async () => this.dial() });
	}

	off(code = 1006) {
		this.on = false;
		for (const drop of [...this.drops]) drop(code);
	}

	emit(event: StreamEvent) {
		for (const listener of [...this.listeners]) listener(event);
	}

	private dial(): ChannelClient {
		if (this.refuse) throw Object.assign(new Error("refused"), { code: this.refuse });
		if (!this.on) throw Object.assign(new Error("no desktop"), { code: 4603 });
		const closing = new Set<(error: { message: string; code: number | null }) => void>();
		const mine = new Set<(event: StreamEvent) => void>();
		let open = true;
		const drop = (code: number) => {
			if (!open) return;
			open = false;
			this.drops.delete(drop);
			for (const listener of mine) this.listeners.delete(listener);
			for (const listener of [...closing]) listener({ code, message: "gone" });
		};
		this.drops.add(drop);
		return {
			get isOpen() {
				return open;
			},
			request: async (method, path) => {
				this.asked.push(`${method} ${path}`);
				const route = path.split("?")[0]!;
				const { status, body } = this.respond?.(method, path) ?? {
					status: route in this.answers ? 200 : 404,
					body: this.answers[route] ?? { error: "not found" },
				};
				return {
					status,
					headers: { "content-type": "application/json" },
					body: utf8(JSON.stringify(body)),
					text: () => JSON.stringify(body),
					json: <T,>() => body as T,
				};
			},
			subscribe: (path, handlers) => {
				this.streams.push(path);
				mine.add(handlers.onEvent);
				this.listeners.add(handlers.onEvent);
				return {
					cancel: () => {
						mine.delete(handlers.onEvent);
						this.listeners.delete(handlers.onEvent);
					},
				};
			},
			ping: () => Promise.resolve(),
			close: () => drop(1000),
			onClose: (listener) => {
				closing.add(listener);
				return () => closing.delete(listener);
			},
		};
	}
}

const VPS: MachineAddress = { id: "m-1", name: "VPS", relay: "wss://relay.test", room: "room", publicKey: toBase64Url(new Uint8Array(32)) };
const SESSIONS = "/api/v1/sessions/search";
const ATTENTION = "/api/v1/mobile/attention";

function memory(machines: MachineAddress[] = [], lists: Record<string, unknown> = {}) {
	const kept = { name: null as string | null, machines, lists, cleared: 0 };
	const store: ComputerStore = {
		loadKnown: async () => ({ name: kept.name, machines: kept.machines }),
		saveKnown: async ({ name, machines }) => void Object.assign(kept, { name, machines }),
		loadLists: async () => kept.lists,
		saveLists: async (next) => void (kept.lists = next),
		clear: async () => {
			kept.machines = [];
			kept.lists = {};
			kept.cleared += 1;
		},
	};
	return { kept, store };
}

const row = (sessionId: string, updatedAt: string, more = {}) => ({
	sessionId,
	workspaceId: `w-${sessionId}`,
	updatedAt,
	snippet: "said",
	...more,
});
const onVps = { machine: "VPS", machineId: "m-1", machineReach: "online" };

function pair() {
	const mac = new Computer();
	const vps = new Computer();
	mac.answers = {
		[MACHINES_PATH]: { machines: [VPS] },
		[SESSIONS]: [row("mac", "2026-01-02"), row("vps", "2026-01-01", onVps)],
		[ATTENTION]: { snapshotId: "a", items: [{ workspaceId: "w-mac" }], running: [], requests: [{ sessionId: "mac" }] },
	};
	vps.answers = {
		[SESSIONS]: [row("vps", "2026-01-03")],
		[ATTENTION]: { snapshotId: "b", items: [{ workspaceId: "w-vps" }], running: [], requests: [{ sessionId: "vps" }] },
	};
	return { mac, vps };
}

const settle = (ms = 0) => vi.advanceTimersByTimeAsync(ms);

describe("ComputersBackend", () => {
	let open: ComputersBackend[] = [];
	const start = (mac: Computer, vps: Computer, store: ComputerStore) => {
		const backend = new ComputersBackend(mac.link(), () => vps.link(), store);
		open.push(backend);
		return backend;
	};
	beforeEach(() => vi.useFakeTimers());
	afterEach(() => {
		for (const backend of open) backend.dispose();
		open = [];
		vi.useRealTimers();
	});

	it("learns the machines from the desktop and keeps them", async () => {
		const { mac, vps } = pair();
		const { kept, store } = memory();
		start(mac, vps, store);
		await settle();
		expect(kept.machines).toEqual([VPS]);
		expect(vps.asked).toEqual([`GET ${SESSIONS}?limit=120&own=1`]);
	});

	it("reads the lists from the desktop alone while it answers", async () => {
		const { mac, vps } = pair();
		const backend = start(mac, vps, memory().store);
		await settle();
		vps.asked = [];
		const rows = await backend.request<{ sessionId: string }[]>("GET", `${SESSIONS}?limit=60`);
		expect(rows.map((r) => r.sessionId)).toEqual(["mac", "vps"]);
		expect(vps.asked).toEqual([]);
	});

	it("sends an action to the task's machine once, and through the desktop when that is away", async () => {
		const { mac, vps } = pair();
		const turns = "/api/v1/sessions/vps/turns";
		for (const computer of [mac, vps]) computer.answers[turns] = { ok: true };
		const backend = start(mac, vps, memory().store);
		await settle();
		await backend.request("GET", `${SESSIONS}?limit=60`);
		await backend.request("POST", turns, {});
		expect(vps.asked).toContain(`POST ${turns}`);
		expect(mac.asked).not.toContain(`POST ${turns}`);
		vps.off();
		await backend.request("POST", turns, {});
		expect(mac.asked.filter((asked) => asked === `POST ${turns}`)).toHaveLength(1);
	});

	it("does not repeat on the desktop an action the machine refused", async () => {
		const { mac, vps } = pair();
		vps.respond = (method) => (method === "POST" ? { status: 409, body: { error: "taken" } } : null);
		const backend = start(mac, vps, memory().store);
		await settle();
		await backend.request("GET", `${SESSIONS}?limit=60`);
		await expect(backend.request("POST", "/api/v1/sessions/vps/turns", {})).rejects.toMatchObject({ status: 409 });
		expect(mac.asked.some((asked) => asked.startsWith("POST"))).toBe(false);
	});

	it("joins the machines' lists with the desktop's last ones when it goes away", async () => {
		const { mac, vps } = pair();
		const backend = start(mac, vps, memory().store);
		await settle();
		await backend.request("GET", `${SESSIONS}?limit=60`);
		await backend.request("GET", ATTENTION);
		mac.off();
		await settle(3_000);
		expect(backend.state().kind).toBe("online");
		const rows = await backend.request<Record<string, unknown>[]>("GET", `${SESSIONS}?limit=60`);
		expect(rows.map((r) => [r.sessionId, r.machineReach])).toEqual([
			["vps", "online"],
			["mac", "away"],
		]);
		const first = await backend.request<Record<string, any>>("GET", ATTENTION);
		expect(first.items.map((r: any) => r.workspaceId)).toEqual(["w-mac", "w-vps"]);
		expect(first.requests).toEqual([{ sessionId: "vps", ...onVps }]);
		const again = await backend.request("GET", `${ATTENTION}?after=${encodeURIComponent(first.snapshotId)}`);
		expect(again).toEqual({ unchanged: true, snapshotId: first.snapshotId });
	});

	it("opens with the desktop off, from what the phone kept", async () => {
		const { mac, vps } = pair();
		mac.on = false;
		vps.answers["/api/v1/sessions/vps/turns"] = { ok: true };
		const { store } = memory([VPS], { "home:sessions": [row("mac", "2026-01-02")] });
		const backend = start(mac, vps, store);
		// Straight from a notification: nobody read a list yet.
		const sent = backend.request("POST", "/api/v1/sessions/vps/turns", {});
		const listed = backend.request<{ sessionId: string }[]>("GET", `${SESSIONS}?limit=60`);
		await settle(3_000);
		await expect(sent).resolves.toEqual({ ok: true });
		expect((await listed).map((r) => r.sessionId)).toEqual(["vps", "mac"]);
	});

	it("says when each computer arrives, and which ones are up", async () => {
		const { mac, vps } = pair();
		mac.on = false;
		const backend = start(mac, vps, memory([VPS]).store);
		let arrivals = 0;
		backend.onArrival(() => (arrivals += 1));
		await settle(1_000);
		expect([arrivals, backend.online().length]).toEqual([1, 1]);
		mac.on = true;
		backend.reconnectNow();
		await settle(1_000);
		expect([arrivals, backend.online().length]).toEqual([2, 2]);
		vps.off();
		expect(backend.online()).toHaveLength(1);
	});

	it("says it is offline once, without waiting twice, when nobody is up", async () => {
		const { mac, vps } = pair();
		mac.on = false;
		vps.on = false;
		const backend = start(mac, vps, memory([VPS]).store);
		let failed = false;
		backend.request("GET", `${SESSIONS}?limit=60`).catch(() => (failed = true));
		await settle(15_000);
		expect(failed).toBe(true);
	});

	it("creates a task on the machine named, directly or through the desktop", async () => {
		const { mac, vps } = pair();
		for (const computer of [mac, vps]) computer.answers["/api/v1/mobile/tasks"] = { sessionId: "new" };
		const backend = start(mac, vps, memory().store);
		await settle();
		await backend.request("POST", "/api/v1/mobile/tasks?machineId=m-1", {});
		expect(vps.asked).toContain("POST /api/v1/mobile/tasks");
		vps.off();
		await backend.request("POST", "/api/v1/mobile/tasks?machineId=m-1", {});
		expect(mac.asked).toContain("POST /api/v1/mobile/tasks?machineId=m-1");
	});

	it("moves a task's stream to the desktop from the cursor on", async () => {
		const { mac, vps } = pair();
		const backend = start(mac, vps, memory().store);
		await settle();
		await backend.request("GET", `${SESSIONS}?limit=60`);
		let after = 1;
		const opens: boolean[] = [];
		const seen: StreamEvent[] = [];
		const stop = backend.subscribe(() => `/api/v1/events/stream?sessionId=vps&after=${after}`, {
			onOpen: (again) => opens.push(again),
			onEvent: (event) => seen.push(event),
		});
		expect(vps.streams).toContain("/api/v1/events/stream?sessionId=vps&after=1");
		after = 7;
		vps.off();
		expect(mac.streams).toContain("/api/v1/events/stream?sessionId=vps&after=7");
		expect(opens).toEqual([false, true]);
		mac.emit({ event: "core-event", data: {}, seq: 8 });
		expect(seen).toHaveLength(1);
		stop();
		mac.emit({ event: "core-event", data: {}, seq: 9 });
		expect(seen).toHaveLength(1);
	});

	it("tells the screens to read again when the desktop goes away", async () => {
		const { mac, vps } = pair();
		const backend = start(mac, vps, memory().store);
		await settle();
		const opens: boolean[] = [];
		backend.subscribe(() => "/api/v1/events/stream?kinds=lifecycle", { onOpen: (again) => opens.push(again), onEvent: () => {} });
		expect(opens).toEqual([false]);
		mac.off();
		await settle(3_000);
		expect(opens).toEqual([false, true]);
	});

	it("says the desktop is away by its name, and nothing on a blip", async () => {
		const { mac, vps } = pair();
		mac.answers[MACHINES_PATH] = { name: "MacBook Pro", machines: [VPS] };
		const { kept, store } = memory();
		const backend = start(mac, vps, store);
		await settle();
		expect(kept.name).toBe("MacBook Pro");
		mac.off();
		mac.on = true;
		const seen: boolean[] = [];
		backend.onState(() => seen.push(backend.computers().homeAway));
		await settle(5_000);
		expect(seen).not.toContain(true);
		mac.off();
		await settle(3_000);
		expect(backend.computers()).toMatchObject({
			home: { name: "MacBook Pro" },
			machines: [{ id: "m-1", name: "VPS", state: { kind: "online" } }],
			homeAway: true,
		});
		mac.on = true;
		backend.reconnectNow();
		await settle();
		expect(backend.computers().homeAway).toBe(false);
	});

	it("says nobody answers once each refused a call, with the last lists and when they were read", async () => {
		const { mac, vps } = pair();
		const { kept, store } = memory();
		const before = start(mac, vps, store);
		await settle();
		await before.request("GET", `${SESSIONS}?limit=60`);
		await before.request("GET", ATTENTION);
		const readAt = Date.now();
		await settle(2_000);
		before.dispose();
		mac.on = false;
		vps.on = false;
		await settle(3_600_000);
		const backend = start(mac, vps, store);
		const seen: boolean[] = [];
		backend.onState(() => seen.push(!!backend.computers().nobody));
		await settle(1);
		expect(backend.computers()).toMatchObject({ homeAway: true, nobody: { listsAt: readAt } });
		const rows = await backend.request<{ sessionId: string; machineReach: string }[]>("GET", `${SESSIONS}?limit=60`);
		expect(rows.map((r) => [r.sessionId, r.machineReach])).toEqual([
			["mac", "away"],
			["vps", "away"],
		]);
		await expect(backend.request("GET", ATTENTION)).resolves.toMatchObject({ items: [], running: [], requests: [] });
		// The retries go on and do not take it back.
		seen.length = 0;
		await settle(60_000);
		expect(seen.length).toBeGreaterThan(0);
		expect(seen).not.toContain(false);
		expect(kept.lists.readAt).toBe(readAt);
		vps.on = true;
		backend.reconnectNow();
		await settle();
		expect(backend.computers()).toMatchObject({ homeAway: true, nobody: null });
	});

	it("shows the desktop's last lists on a phone that knows only it", async () => {
		const { mac, vps } = pair();
		mac.on = false;
		const lists = { "home:sessions": [row("mac", "2026-01-02")] };
		const backend = start(mac, vps, memory([], lists).store);
		await settle(1);
		expect(backend.computers().nobody).toEqual({ listsAt: null });
		await expect(backend.request("GET", `${SESSIONS}?limit=60`)).resolves.toMatchObject([{ sessionId: "mac", machineReach: "away" }]);
	});

	it("says nothing while a machine may still answer, nor right after the app comes back", async () => {
		const { mac } = pair();
		mac.on = false;
		let answer = () => {};
		const slow = new RemoteBackend({
			random: () => 1,
			connect: () => new Promise((_, refuse) => (answer = () => refuse(Object.assign(new Error("no desktop"), { code: 4603 })))),
		});
		const backend = new ComputersBackend(mac.link(), () => slow, memory([VPS]).store);
		open.push(backend);
		await settle(3_000);
		expect(backend.computers().nobody).toBeNull();
		answer();
		await settle();
		expect(backend.computers().nobody).not.toBeNull();
		void backend.foreground();
		expect(backend.computers().nobody).toBeNull();
		await settle(5_000);
		expect(backend.computers().nobody).not.toBeNull();
	});

	it("tells the screens to read again when the last computer goes away", async () => {
		const { mac, vps } = pair();
		const backend = start(mac, vps, memory().store);
		await settle();
		mac.off();
		await settle(3_000);
		const opened: boolean[] = [];
		backend.subscribe(() => "/api/v1/events/stream?kinds=lifecycle", { onEvent: () => {}, onOpen: (again) => opened.push(again) });
		await settle();
		opened.length = 0;
		vps.off();
		await settle(6_000);
		expect(opened).toContain(true);
	});

	const team = "/api/v1/mobile/agents";

	it("keeps the team's faces, never what it said, with the desktop away", async () => {
		const { mac, vps } = pair();
		const face = { id: "a", name: "Revisor", preset: null, avatar: { shape: "block" } };
		mac.answers[team] = { snapshotId: "t", agents: [{ ...face, state: "working", said: { text: "secret" } }] };
		const backend = start(mac, vps, memory().store);
		await settle();
		await backend.request("GET", team);
		mac.off();
		await settle(3_000);
		await expect(backend.request("GET", `${team}?after=t`)).resolves.toEqual({ agents: [face] });
	});

	const ofVps = (path: string) => `${path}${path.includes("?") ? "&" : "?"}machineId=m-1`;
	const agent = (name: string) => ({ id: "same-id", name, preset: null, avatar: { shape: "block" } });

	it("asks a machine's team and conversation of that machine alone", async () => {
		const { mac, vps } = pair();
		mac.answers[team] = { snapshotId: "a", agents: [agent("On the Mac")] };
		vps.answers[team] = { snapshotId: "b", agents: [agent("On the VPS")] };
		vps.answers["/api/v1/mobile/room"] = { lines: [{ sessionId: "talk" }] };
		vps.answers["/api/v1/sessions/talk/abort"] = {};
		const backend = start(mac, vps, memory().store);
		await settle();
		await expect(backend.request("GET", team)).resolves.toMatchObject({ agents: [{ name: "On the Mac" }] });
		await expect(backend.request("GET", ofVps(team))).resolves.toMatchObject({ agents: [{ name: "On the VPS" }] });
		await backend.request("GET", ofVps("/api/v1/mobile/room?after=x"));
		expect(vps.asked).toContain("GET /api/v1/mobile/room?after=x");
		// Its conversation is known to be there: "Parar" goes to it.
		await backend.request("POST", "/api/v1/sessions/talk/abort", {});
		expect(vps.asked).toContain("POST /api/v1/sessions/talk/abort");
		mac.asked = [];
		vps.off();
		await settle(3_000);
		// The Mac is there, and would answer with its own team.
		await expect(backend.request("GET", ofVps(team))).resolves.toEqual({ agents: [agent("On the VPS")] });
		await expect(backend.request("POST", ofVps("/api/v1/mobile/room/messages"), { text: "oi" })).rejects.toThrow("Sem conexão");
		expect(mac.asked.filter((path) => path.includes("/agents") || path.includes("/room"))).toEqual([]);
		await expect(backend.request("GET", `${team}?machineId=gone`)).rejects.toThrow("não está mais ligada");
	});

	it("talks to the machine's team with the desktop off", async () => {
		const { mac, vps } = pair();
		vps.answers["/api/v1/mobile/room/messages"] = { sessionId: "talk", agentName: "Coordenador" };
		const backend = start(mac, vps, memory().store);
		await settle();
		mac.off();
		await settle(3_000);
		await expect(backend.request("POST", ofVps("/api/v1/mobile/room/messages"), { text: "oi" })).resolves.toMatchObject({ sessionId: "talk" });
		expect(vps.asked.filter((path) => path.startsWith("POST"))).toEqual(["POST /api/v1/mobile/room/messages"]);
	});

	it("says a machine is away only past a blip", async () => {
		const { mac, vps } = pair();
		const backend = start(mac, vps, memory().store);
		await settle();
		const away = () => backend.computers().machines[0]!.away;
		vps.off();
		await settle(1_000);
		expect(away()).toBe(false);
		await settle(2_000);
		expect(away()).toBe(true);
		vps.on = true;
		backend.reconnectNow();
		await settle();
		expect(away()).toBe(false);
	});

	it("moves a task's stream back to its machine, once", async () => {
		const { mac, vps } = pair();
		const backend = start(mac, vps, memory().store);
		await settle();
		await backend.request("GET", `${SESSIONS}?limit=60`);
		vps.off();
		const seen: StreamEvent[] = [];
		backend.subscribe(() => "/api/v1/events/stream?sessionId=vps&after=1", { onEvent: (event) => seen.push(event) });
		vps.on = true;
		await settle(2_000);
		expect(vps.streams.filter((path) => path.includes("sessionId=vps"))).toHaveLength(1);
		vps.emit({ event: "core-event", data: {}, seq: 2 });
		mac.emit({ event: "core-event", data: {}, seq: 2 });
		expect(seen).toHaveLength(1);
	});

	it("tells the screens when one machine goes away and another stays", async () => {
		const { mac, vps } = pair();
		mac.on = false;
		const other = new Computer();
		const backend = new ComputersBackend(
			mac.link(),
			(address) => (address.id === "m-1" ? vps : other).link(),
			memory([VPS, { ...VPS, id: "m-2" }]).store,
		);
		open.push(backend);
		await settle();
		let opens = 0;
		backend.subscribe(() => "/api/v1/events/stream?kinds=lifecycle", { onOpen: () => (opens += 1), onEvent: () => {} });
		const before = opens;
		vps.off();
		expect(opens).toBe(before + 1);
	});

	it("drops a machine the desktop no longer lists, and asks again on a change", async () => {
		const { mac, vps } = pair();
		const { kept, store } = memory();
		const backend = start(mac, vps, store);
		await settle();
		mac.answers[MACHINES_PATH] = { machines: [] };
		mac.emit({ event: "machine-lists", data: {} });
		await settle();
		expect(kept.machines).toEqual([]);
		mac.off();
		expect(backend.state().kind).not.toBe("online");
	});

	it("keeps working through a desktop from before this", async () => {
		const { mac, vps } = pair();
		delete mac.answers[MACHINES_PATH];
		const { kept, store } = memory([VPS]);
		const backend = start(mac, vps, store);
		await settle();
		expect(kept.machines).toEqual([]);
		await expect(backend.request("GET", `${SESSIONS}?limit=60`)).resolves.toHaveLength(2);
	});

	it("forgets machines and lists when the desktop revoked the phone", async () => {
		const { mac, vps } = pair();
		const { kept, store } = memory();
		const backend = start(mac, vps, store);
		await settle();
		await backend.request("GET", `${SESSIONS}?limit=60`);
		mac.off(4499);
		await settle(5_000);
		expect(backend.state().kind).toBe("unpaired");
		expect(kept).toMatchObject({ machines: [], lists: {}, cleared: 1 });
	});

	it("goes on without a desktop that fell asleep holding its socket", async () => {
		const { mac, vps } = pair();
		const home = mac.link();
		const backend = new ComputersBackend(home, () => vps.link(), memory().store);
		open.push(backend);
		await settle();
		vi.spyOn(home, "request").mockImplementation(
			() =>
				new Promise((_resolve, reject) => {
					home.onState((state) => {
						if (state.kind !== "online") reject(new Error("gone"));
					});
				}),
		);
		vi.spyOn(home, "foreground").mockImplementation(async () => mac.off());
		const rows = backend.request<{ sessionId: string }[]>("GET", `${SESSIONS}?limit=60`);
		await settle(6_000);
		expect((await rows).map((r) => r.sessionId)).toEqual(["vps"]);
	});
});

describe("what a path is about", () => {
	it("tells tasks, machines and lists apart", () => {
		expect(targetOf("POST", "/api/v1/sessions/s-1/queue/q")).toEqual({ kind: "owner", id: "s-1" });
		expect(targetOf("GET", "/api/v1/mobile/workspaces/w-1/delivery/forge")).toEqual({ kind: "owner", id: "w-1" });
		expect(targetOf("GET", "/api/v1/sessions/search?limit=60")).toEqual({ kind: "lists", route: "sessions" });
		expect(targetOf("GET", "/api/v1/mobile/repositories/%2Fsrv%2Fapp/files?q=a&machineId=m-1")).toEqual({
			kind: "machine",
			id: "m-1",
			path: "/api/v1/mobile/repositories/%2Fsrv%2Fapp/files?q=a",
		});
		expect(targetOf("GET", "/api/v1/mobile/room")).toEqual({ kind: "home" });
		expect(targetOf("GET", "/api/v1/events/stream?kinds=lifecycle")).toEqual({ kind: "home" });
	});

	it("says how old a list is", () => {
		const now = new Date(2026, 11, 26, 9, 5).getTime();
		expect(listAge(new Date(2026, 11, 26, 8, 40).getTime(), now)).toBe("das 08:40");
		expect(listAge(new Date(2026, 11, 25, 18, 40).getTime(), now)).toBe("de ontem, 18:40");
		expect(listAge(new Date(2026, 11, 3, 18, 40).getTime(), now)).toBe("de 03/12, 18:40");
	});

	it("keeps no conversation on the phone's disk", () => {
		expect(forDisk({ "home:sessions": [row("a", "x")], "home:attention": { requests: [{ sessionId: "a" }] } })).toEqual({
			"home:sessions": [{ ...row("a", "x"), snippet: null }],
			"home:attention": { requests: [] },
		});
	});
});
