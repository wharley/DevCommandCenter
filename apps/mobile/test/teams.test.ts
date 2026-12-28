import { describe, expect, it } from "vitest";
import { openingComputer, shownComputer, teamComputers, type TeamComputer } from "../src/backend/teamComputers";
import { Teams } from "../src/backend/teams";
import { ApiError } from "../src/backend/types";

const MAC: TeamComputer = { id: null, name: "MacBook Air", icon: "monitor", online: true, away: false };
const VPS: TeamComputer = { id: "m-1", name: "VPS Exemplo", icon: "server", online: true, away: false };
const off = (computer: TeamComputer): TeamComputer => ({ ...computer, online: false, away: true });

describe("the team the home opens on", () => {
	it("is the desktop's, or the last one picked", () => {
		expect(openingComputer([MAC, VPS], null)).toBe(MAC);
		expect(openingComputer([MAC, VPS], "m-1")).toBe(VPS);
		expect(openingComputer([MAC, VPS], "gone")).toBe(MAC);
	});

	it("is one that answers while that is away, and that one with nobody there", () => {
		expect(openingComputer([off(MAC), VPS], null)).toBe(VPS);
		expect(openingComputer([MAC, off(VPS)], "m-1")).toBe(MAC);
		const none = [off(MAC), off(VPS)];
		expect(openingComputer(none, "m-1")).toBe(none[1]);
		// Still connecting: not away yet, so nothing swaps.
		expect(openingComputer([{ ...MAC, online: false }, VPS], null).id).toBeNull();
	});

	it("stays under the person once settled, and never on a machine that left", () => {
		const macOff = off(MAC);
		expect(shownComputer([macOff, VPS], { id: null }, null)).toBe(macOff);
		expect(shownComputer([macOff, VPS], null, null)).toBe(VPS);
		expect(shownComputer([MAC], { id: "m-1" }, "m-1")).toBe(MAC);
	});

	it("names every computer, the demo only its own", () => {
		expect(teamComputers(null)).toHaveLength(1);
		const online = { kind: "online" } as const;
		const machines = [{ id: "m-1", name: "VPS Exemplo", state: online, away: false }];
		expect(teamComputers({ home: { name: "MacBook Air", state: online }, machines, homeAway: false, nobody: null })).toEqual([MAC, VPS]);
	});
});

/** Two computers with an agent of the same id. */
function twoTeams() {
	const asked: string[] = [];
	const answers = new Map<string, () => unknown>([
		["home", () => ({ snapshotId: "a", agents: [{ id: "same-id", name: "On the Mac", state: "asleep" }] })],
		["m-1", () => ({ snapshotId: "b", agents: [{ id: "same-id", name: "On the VPS", state: "needsYou" }] })],
	]);
	const backend = {
		request: async <T,>(_method: string, path: string): Promise<T> => {
			asked.push(path);
			const params = new URLSearchParams(path.split("?")[1] ?? "");
			return answers.get(params.get("machineId") ?? "home")!() as T;
		},
	};
	const teams = new Teams(backend, () => {}, () => 7);
	return { asked, answers, teams };
}
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("each computer's team", () => {
	it("stays its own with the same id on both", async () => {
		const { asked, teams } = twoTeams();
		teams.keep([null, "m-1"]);
		await settle();
		expect(teams.team(null).agents.map((agent) => agent.name)).toEqual(["On the Mac"]);
		expect(teams.team("m-1").agents).toMatchObject([{ name: "On the VPS", state: "needsYou" }]);
		teams.read("m-1");
		expect(asked.at(-1)).toBe("/api/v1/mobile/agents?after=b&machineId=m-1");
	});

	it("keeps the last team, and says why there is no other", async () => {
		const { answers, teams } = twoTeams();
		teams.keep(["m-1"]);
		await settle();
		const fails = async (error: Error) => {
			answers.set("m-1", () => {
				throw error;
			});
			teams.read("m-1");
			await settle();
			expect(teams.team("m-1").agents).toHaveLength(1);
			return teams.team("m-1").status;
		};
		expect(await fails(new Error("no connection"))).toBe("offline");
		expect(await fails(new ApiError(404, "not found"))).toBe("old");
		expect(await fails(new ApiError(500, "broken"))).toBe("failed");
	});

	it("does not take the faces kept of a computer away for an answer", async () => {
		const { answers, teams } = twoTeams();
		answers.set("m-1", () => ({ agents: [{ id: "same-id", name: "On the VPS" }] }));
		teams.keep([null, "m-1"]);
		await settle();
		expect(teams.team("m-1")).toMatchObject({ status: "ready", answeredAt: 0 });
		expect(teams.team(null).answeredAt).toBe(7);
	});

	it("reads once more for what came while it was reading", async () => {
		const { asked, teams } = twoTeams();
		teams.keep([null]);
		teams.read(null);
		teams.read(null);
		await settle();
		expect(asked).toHaveLength(2);
	});

	it("forgets a machine that left, its late answer too", async () => {
		const { teams } = twoTeams();
		teams.keep([null, "m-1"]);
		teams.keep([null]);
		await settle();
		expect(teams.team("m-1").agents).toEqual([]);
	});
});
