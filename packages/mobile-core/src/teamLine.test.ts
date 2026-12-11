import { describe, expect, it } from "vitest";
import { clayMascotSvg, clayPoseOf, type ClayInks } from "./clayMascot.ts";
import type { ResidentAgent } from "./residentAgents.ts";
import { arrangeTeam, coordinatorState, elapsedLabel, teamIsOnlyTheHouse, teamLine } from "./teamLine.ts";

const avatar = { color: "blue", arms: 3, eyes: "round", shape: "drop", accessory: "none" };

function agent(id: string, patch: Partial<ResidentAgent> = {}): ResidentAgent {
	return { id, name: id, preset: null, avatar, state: "asleep", now: null, said: null, conversationSessionId: null, last: null, ...patch };
}

const at = Date.parse("2026-12-11T14:00:00Z");

describe("the team's column", () => {
	it("says what each one does now, by the desktop's priority", () => {
		const task = { task: "Botão de pagar", startedAt: "2026-12-11T13:48:00Z", replying: true };
		expect(teamLine(agent("a", { state: "needsYou", now: task }), at)).toEqual({ text: "Precisa de você", tone: "urgent", time: "agora" });
		expect(teamLine(agent("a", { state: "working", now: task }), at)).toEqual({ text: "Botão de pagar", tone: "active", time: "12 min" });
		expect(teamLine(agent("a", { state: "working", now: { task: null, startedAt: null, replying: true } }), at).text).toBe("Respondendo…");
		expect(teamLine(agent("a", { state: "working" }), at).text).toBe("Trabalhando");
		expect(teamLine(agent("a", { state: "watching" }), at)).toEqual({ text: "De olho nos gatilhos", tone: "quiet", time: "" });
		expect(teamLine(agent("a"), at).text).toBe("Disponível");
		expect(elapsedLabel("2026-12-11T12:55:00Z", at)).toBe("1 h 5 min");
		expect([coordinatorState("asleep"), coordinatorState("working")]).toEqual(["watching", "working"]);
		expect(elapsedLabel("2026-12-11T13:59:30Z", at)).toBe("");
	});

	it("puts the Coordinator first, then who needs you, then the busiest", () => {
		const order = arrangeTeam([
			agent("asleep"),
			agent("busy", { state: "working" }),
			agent("asks", { state: "needsYou" }),
			agent("coord", { preset: "guide" }),
			agent("eyes", { state: "watching" }),
		]).map(({ agent, place }) => `${agent.id}:${place}`);
		expect(order).toEqual(["coord:coordinator", "asks:needsYou", "busy:team", "eyes:team", "asleep:team"]);
	});

	it("knows a team that has only what comes ready", () => {
		expect(teamIsOnlyTheHouse([agent("c", { preset: "guide" }), agent("r", { preset: "reviewer" })])).toBe(true);
		expect(teamIsOnlyTheHouse([agent("c", { preset: "guide" }), agent("front")])).toBe(false);
	});
});

describe("the clay mascot", () => {
	const inks: ClayInks = { ground: "#fff", attention: "#f5b13d", success: "#0a7f58", failure: "#c93a2a", running: "#2457c5", muted: "#eee", mutedFg: "#888" };

	it("draws the desktop's body, eyes and badge", () => {
		const working = clayMascotSvg({ shape: "drop", color: "blue", dark: false, ...clayPoseOf("working"), inks }, 32);
		expect(working).toContain("M50 8 C60 26");
		expect(working).toContain('rx="5.6" ry="5.4"');
		expect(working).toContain('fill="#2457c5"');
		// Small ones wear no badge.
		expect(clayMascotSvg({ shape: "drop", color: "blue", dark: false, ...clayPoseOf("working"), inks }, 16)).not.toContain("#2457c5");
		// The coordinator's ink flips in the dark.
		expect(clayMascotSvg({ shape: "octopus", color: "ink", dark: true, pose: "idle", badge: null, inks }, 48)).toContain("#ecebe6");
		expect(clayMascotSvg({ shape: "octopus", color: "ink", dark: false, pose: "idle", badge: null, inks }, 48)).toContain("#2b2a30");
		const asleep = clayMascotSvg({ shape: "cat", color: "orange", dark: false, ...clayPoseOf("asleep"), inks }, 48);
		expect(asleep).toContain('opacity="0.78"');
		expect(asleep).toContain("M76 14h7");
		const failed = clayMascotSvg({ shape: "octopus", color: "ink", dark: false, pose: "failed", badge: "failed", inks }, 24);
		expect(failed).toContain('rx="5" ry="4.4"');
		expect(failed).toContain("#c93a2a");
		// Nothing the phone can't draw.
		expect(asleep).not.toContain("feTurbulence");
		expect(asleep).not.toContain("feGaussianBlur");
	});

	it("splits the body that moves from the shadow and badge that stay", () => {
		const look = { shape: "ghost", color: "violet", dark: false, ...clayPoseOf("needsYou"), inks };
		const body = clayMascotSvg(look, 32, "body");
		expect(body).not.toContain('cy="94"');
		expect(body).not.toContain("#f5b13d");
		expect(clayMascotSvg(look, 32, "shadow")).toContain('cy="94"');
		expect(clayMascotSvg(look, 32, "shadow")).not.toContain("#f5b13d");
		expect(clayMascotSvg(look, 32, "badge")).toContain("#f5b13d");
		expect(clayMascotSvg(look, 32, "badge")).not.toContain("radialGradient");
	});
});
