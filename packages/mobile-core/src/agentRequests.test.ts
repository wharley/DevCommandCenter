import { describe, expect, it } from "vitest";
import {
	agentRequestTitle,
	agentRequestsForSession,
	allowBlocker,
	browserOpenNotice,
	BROWSER_HANDOFF_NOTICE,
	conflictOutcome,
	outcomeText,
	parseAgentRequests,
	secondsLeft,
	simulatorNotice,
} from "./agentRequests.ts";

const now = 1_000_000;
const wire = {
	requests: [
		{ requestId: "bo-1", sessionId: "s1", workspaceId: "w1", providerId: "claude", reason: "docs", expiresAtMs: now + 30_000, kind: "browserOpen", url: "https://docs.example.com" },
		{ requestId: "cu-1", sessionId: "s2", workspaceId: "w2", providerId: "codex", reason: "abrir o Figma", expiresAtMs: now + 10_500, kind: "computerControl", apps: [{ bundleId: "com.figma.Desktop", name: "Figma" }, { bundleId: "" }], blocker: null },
		{ requestId: "x", sessionId: "s1", kind: "somethingNew" },
		{ requestId: "bc-1", sessionId: "s3", workspaceId: "w3", providerId: "codex", reason: "", expiresAtMs: now + 60_000, kind: "browserClick", url: "https://shop.test/cart", label: "Finalizar compra" },
		{ requestId: "bc-2", sessionId: "s3", kind: "browserClick", url: "https://shop.test/cart" },
		{ requestId: "bo-2", sessionId: "s1", expiresAtMs: now - 1, kind: "browserOpen", url: "https://old.example" },
	],
};

describe("agent requests", () => {
	it("parses both kinds as the desktop serves them and drops unknown ones", () => {
		const requests = parseAgentRequests(wire);
		expect(requests.map((r) => r.requestId)).toEqual(["bo-1", "cu-1", "bc-1", "bo-2"]);
		const click = requests[2]!;
		expect(click.kind === "browserClick" && click.label).toBe("Finalizar compra");
		expect(agentRequestTitle(click)).toBe("Permitir este clique");
		expect(allowBlocker(click, [], now)).toBeNull();
		const computer = requests[1]!;
		expect(computer.kind === "computerControl" && computer.apps).toEqual([{ bundleId: "com.figma.Desktop", name: "Figma" }]);
		// An older desktop sends no apps to start checked.
		expect(computer.kind === "computerControl" && computer.requestedBundleIds).toEqual([]);
		expect(parseAgentRequests(null)).toEqual([]);
	});

	it("asks for the Mac's simulator for a machine's agent", () => {
		const asked = { requestId: "sim-1", sessionId: "s1", expiresAtMs: now + 1, kind: "simulatorUse", machine: "VPS", simulator: "iPhone 17 Pro · iOS 26.5" };
		const [request, ...rest] = parseAgentRequests({ requests: [asked, { ...asked, machine: undefined }] });
		expect(rest).toEqual([]);
		expect(request!.kind).toBe("simulatorUse");
		expect(agentRequestTitle(request!)).toBe("Usar o simulador do Mac?");
		expect(allowBlocker(request!, [], now)).toBeNull();
		expect(simulatorNotice("VPS")).toBe("Roda em VPS. O simulador abre no seu Mac.");
	});

	it("says where the page opens", () => {
		const [here] = parseAgentRequests(wire);
		expect(browserOpenNotice(here!)).toBe(BROWSER_HANDOFF_NOTICE);
		const [there] = parseAgentRequests({ requests: [{ ...wire.requests[0], machine: "VPS", machineId: "m-1" }] });
		expect(browserOpenNotice(there!)).toBe("A página abre no navegador da VPS.");
	});

	it("starts checked only at apps the request lists", () => {
		const [request] = parseAgentRequests({
			requests: [
				{
					requestId: "cu-2",
					sessionId: "s2",
					kind: "computerControl",
					apps: [
						{ bundleId: "company.thebrowser.dia", name: "Dia" },
						{ bundleId: "com.google.Chrome", name: "Google Chrome" },
					],
					blocker: null,
					requestedBundleIds: ["company.thebrowser.dia", "com.google.Chrome", "com.not.listed", 7],
				},
			],
		});
		expect(request?.kind === "computerControl" && request.requestedBundleIds).toEqual([
			"company.thebrowser.dia",
			"com.google.Chrome",
		]);
	});

	it("keeps only open requests of the thread", () => {
		const requests = parseAgentRequests(wire);
		expect(agentRequestsForSession(requests, "s1", now).map((r) => r.requestId)).toEqual(["bo-1"]);
		expect(secondsLeft(requests[1]!, now)).toBe(11);
	});

	it("says why Permitir is off", () => {
		const [browser, computer, , expired] = parseAgentRequests(wire);
		expect(allowBlocker(browser!, [], now)).toBeNull();
		expect(allowBlocker(computer!, [], now)).toBe("Marque pelo menos um app.");
		expect(allowBlocker(computer!, ["com.figma.Desktop"], now)).toBeNull();
		expect(allowBlocker({ ...computer!, blocker: "Conceda Acessibilidade" } as never, ["a"], now)).toBe("Conceda Acessibilidade");
		expect(allowBlocker(expired!, [], now)).toBe("O pedido expirou.");
	});

	it("reads who answered first from a 409", () => {
		const outcome = conflictOutcome({ ok: false, error: { code: "already_resolved", outcome: { requestId: "bo-1", decision: "denied", by: "desktop", at: "t" } } });
		expect(outcomeText(outcome)).toBe("Esse pedido já foi negado no computador.");
		expect(outcomeText(conflictOutcome({ error: { outcome: { kind: "permission" } } }))).toBe(
			"Esse pedido já tinha sido respondido em outro lugar.",
		);
	});
});
