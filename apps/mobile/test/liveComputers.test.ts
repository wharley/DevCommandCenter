/**
 * The app's own connections against two real DCCs through a real relay: a
 * computer that goes off halfway and a machine that stays. Run by
 * `node scripts/e2e-remote.mjs` (`http_api/machine_phones_e2e.rs` starts it
 * and serves both); skipped without `DCC_E2E_PHONE`.
 */
import { existsSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { generateKeyPair, parsePairingOffer, RemoteClient } from "@dcc/remote-protocol";
import { describe, expect, it } from "vitest";
import { ComputersBackend, machineTarget, type MachineAddress } from "../src/backend/computers";
import { RemoteBackend } from "../src/backend/remote";
import { ApiError, type StreamEvent } from "../src/backend/types";

type Config = { link: string; signals: string; onComputer: string; onMachine: string };
type Row = { sessionId: string; machineId?: string; machineReach?: string };

const config = process.env.DCC_E2E_PHONE ? (JSON.parse(process.env.DCC_E2E_PHONE) as Config) : null;

async function until(what: string, check: () => boolean | Promise<boolean>, timeoutMs = 10_000) {
	const deadline = Date.now() + timeoutMs;
	while (!(await check())) {
		if (Date.now() > deadline) throw new Error(`never: ${what}`);
		await new Promise((resolve) => setTimeout(resolve, 100));
	}
}

describe.skipIf(!config)("a phone with a computer and a machine", () => {
	it("keeps the machine's tasks with the computer off", { timeout: 120_000 }, async () => {
		const { link, signals, onComputer, onMachine } = config!;
		/** The test on the other side does it, then says so. */
		const signal = async (what: string) => {
			writeFileSync(join(signals, what), "");
			await until(what, () => existsSync(join(signals, `${what}.done`)));
		};
		const offer = parsePairingOffer(link);
		const device = { keyPair: generateKeyPair(), name: "iPhone", platform: "ios" };
		const client = await RemoteClient.pair(offer, device);
		const target = { relay: offer.relay, room: offer.room, desktopPublicKey: offer.desktopPublicKey };
		const home = new RemoteBackend({ initial: client, connect: () => RemoteClient.connect(target, device) });
		let known: MachineAddress[] = [];
		const machines: RemoteBackend[] = [];
		const backend = new ComputersBackend(
			home,
			(address) => {
				const machine = new RemoteBackend({ connect: () => RemoteClient.connect(machineTarget(address), device) });
				machines.push(machine);
				return machine;
			},
			{
				loadKnown: async () => null,
				saveKnown: async (next) => void (known = next.machines),
				loadLists: async () => ({}),
				saveLists: async () => {},
				clear: async () => {},
			},
		);
		const read = () => backend.request<Row[]>("GET", "/api/v1/sessions/search?limit=60");
		const find = async (id: string) => (await read()).find((row) => row.sessionId === id);

		await until("the machine is reached directly", () => machines.at(-1)?.state().kind === "online");
		expect(known).toHaveLength(1);
		await until("the computer lists both", async () => !!(await find(onMachine)) && !!(await find(onComputer)));
		expect((await find(onMachine))?.machineId).toBe(known[0]!.id);

		const seen: StreamEvent[] = [];
		const stop = backend.subscribe(() => `/api/v1/events/stream?sessionId=${onMachine}&after=0`, {
			onEvent: (event) => seen.push(event),
		});
		await until("the machine's task replays", () => seen.some((event) => event.event === "replay"));

		await signal("computer-off");
		await until("the computer's channel closed", () => home.state().kind !== "online");
		expect(backend.state().kind).toBe("online");
		expect(await find(onMachine)).toMatchObject({ machineId: known[0]!.id, machineReach: "online" });
		expect(await find(onComputer)).toMatchObject({ machineReach: "away" });
		const events = await backend.request<unknown[]>("GET", `/api/v1/sessions/${onMachine}/events`);
		expect(events.length).toBeGreaterThan(0);

		// The machine's own team, and what is said to it, with the computer off.
		const there = (path: string) => `${path}?machineId=${encodeURIComponent(known[0]!.id)}`;
		const team = await backend.request<{ agents: unknown[] }>("GET", there("/api/v1/mobile/agents"));
		expect(Array.isArray(team.agents)).toBe(true);
		expect(await backend.request("GET", there("/api/v1/mobile/room"))).toHaveProperty("lines");
		// Refused by the machine itself: it has nobody to answer.
		await expect(backend.request("POST", there("/api/v1/mobile/room/messages"), { text: "" })).rejects.toBeInstanceOf(ApiError);

		await signal("computer-on");
		backend.reconnectNow();
		// The relay's "nobody there" only ends in Node 10 s later, when the socket does.
		await until("the computer is back", () => home.state().kind === "online", 20_000);
		expect((await find(onComputer))?.machineReach).toBeUndefined();

		// "Esquecer este computador": the machine lets the phone go too.
		stop();
		await backend.leave();
		await until("the machine closed the channel", () => machines.at(-1)!.state().kind === "unpaired");
		backend.dispose();
	});
});
