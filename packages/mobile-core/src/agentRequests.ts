/**
 * Agent requests outside the permission path, as the desktop serves them
 * (`GET /api/v1/mobile/agent-requests`, `event: agent-requests`): open the
 * in-app Browser at a URL, click a button that sends, pays, publishes or
 * deletes on its page, let the agent drive apps on the Mac, or let a paired
 * machine's agents use the Mac's iOS Simulator.
 *
 * The first answer wins on the desktop; a late one gets 409 with who
 * answered. The phone may approve them all, with what the Mac's screen
 * still has to do said plainly on the card.
 */

export type AgentRequestApp = { bundleId: string; name: string };

type Base = {
	requestId: string;
	sessionId: string;
	workspaceId: string;
	providerId: string;
	reason: string;
	expiresAtMs: number;
	/** The paired machine whose own browser it is about; null on the computer itself. */
	machine: string | null;
};

export type AgentRequest =
	| (Base & { kind: "browserOpen"; url: string })
	| (Base & { kind: "browserClick"; url: string; label: string })
	| (Base & { kind: "simulatorUse"; machine: string; simulator: string })
	| (Base & {
			kind: "computerControl";
			apps: AgentRequestApp[];
			blocker: string | null;
			/** Among `apps`, the ones that start checked: those the agent named plus those the task already had. Empty from an older desktop. */
			requestedBundleIds: string[];
	  });

export type AgentRequestOutcome = {
	requestId: string;
	decision: "allowed" | "denied";
	by: "desktop" | "phone";
	at: string;
};

export const BROWSER_HANDOFF_NOTICE =
	"Login, MFA, CAPTCHA ou pagamento nessa página só podem ser feitos na tela do Mac.";
/** Where the page opens: a machine's own browser, or the Mac's. */
export function browserOpenNotice(request: AgentRequest): string {
	return request.machine ? `A página abre no navegador da ${request.machine}.` : BROWSER_HANDOFF_NOTICE;
}
export const BROWSER_CLICK_NOTICE =
	"O agente quer clicar num botão que pode enviar, pagar, publicar ou apagar algo. Vale só para este clique.";
export const SIMULATOR_NOTICE = "O agente quer ver e tocar no simulador iOS.";
/** Where that agent runs, and where the simulator opens. */
export function simulatorNotice(machine: string): string {
	return `Roda em ${machine}. O simulador abre no seu Mac.`;
}
export const COMPUTER_CONTROL_WARNING =
	"Ao permitir, o agente vai controlar a tela do Mac sem ninguém na frente dele, nos apps que você marcar.";

function text(value: unknown): string | null {
	return typeof value === "string" && value.length > 0 ? value : null;
}

function parseOne(raw: unknown): AgentRequest | null {
	if (!raw || typeof raw !== "object") return null;
	const value = raw as Record<string, unknown>;
	const requestId = text(value.requestId);
	const sessionId = text(value.sessionId);
	if (!requestId || !sessionId) return null;
	const base: Base = {
		requestId,
		sessionId,
		workspaceId: text(value.workspaceId) ?? "",
		providerId: text(value.providerId) ?? "",
		reason: text(value.reason) ?? "",
		expiresAtMs: typeof value.expiresAtMs === "number" ? value.expiresAtMs : 0,
		machine: text(value.machine),
	};
	if (value.kind === "browserOpen") {
		const url = text(value.url);
		return url ? { ...base, kind: "browserOpen", url } : null;
	}
	if (value.kind === "browserClick") {
		const url = text(value.url);
		const label = text(value.label);
		return url && label ? { ...base, kind: "browserClick", url, label } : null;
	}
	if (value.kind === "simulatorUse") {
		const { machine } = base;
		return machine ? { ...base, kind: "simulatorUse", machine, simulator: text(value.simulator) ?? "" } : null;
	}
	if (value.kind === "computerControl") {
		const apps = Array.isArray(value.apps)
			? value.apps.flatMap((app): AgentRequestApp[] => {
					const entry = (app ?? {}) as Record<string, unknown>;
					const bundleId = text(entry.bundleId);
					return bundleId ? [{ bundleId, name: text(entry.name) ?? bundleId }] : [];
				})
			: [];
		const requestedBundleIds = Array.isArray(value.requestedBundleIds)
			? value.requestedBundleIds.filter(
					(id): id is string => typeof id === "string" && apps.some((app) => app.bundleId === id),
				)
			: [];
		return { ...base, kind: "computerControl", apps, blocker: text(value.blocker), requestedBundleIds };
	}
	return null;
}

/** `{ requests: [...] }` from the list route or the stream; unknown kinds dropped. */
export function parseAgentRequests(data: unknown): AgentRequest[] {
	const list = (data as { requests?: unknown } | null)?.requests;
	if (!Array.isArray(list)) return [];
	return list.flatMap((raw) => {
		const request = parseOne(raw);
		return request ? [request] : [];
	});
}

export function agentRequestTitle(request: AgentRequest): string {
	if (request.kind === "browserOpen") return "Abrir o navegador";
	if (request.kind === "browserClick") return "Permitir este clique";
	if (request.kind === "simulatorUse") return "Usar o simulador do Mac?";
	return "Controlar o computador";
}

/** Seconds left to answer; 0 once the agent gave up. */
export function secondsLeft(request: AgentRequest, now = Date.now()): number {
	return Math.max(0, Math.ceil((request.expiresAtMs - now) / 1000));
}

export function openAgentRequests(requests: AgentRequest[], now = Date.now()): AgentRequest[] {
	return requests.filter((request) => request.expiresAtMs > now);
}

export function agentRequestsForSession(requests: AgentRequest[], sessionId: string, now = Date.now()): AgentRequest[] {
	return openAgentRequests(requests, now).filter((request) => request.sessionId === sessionId);
}

/** Why "Permitir" is off, or null when it can be pressed. */
export function allowBlocker(request: AgentRequest, pickedApps: readonly string[], now = Date.now()): string | null {
	if (secondsLeft(request, now) === 0) return "O pedido expirou.";
	if (request.kind !== "computerControl") return null;
	if (request.blocker) return request.blocker;
	if (pickedApps.length === 0) return "Marque pelo menos um app.";
	return null;
}

/** The body of a 409: who answered first, in words. */
export function outcomeText(outcome: AgentRequestOutcome | null | undefined): string {
	if (!outcome) return "Esse pedido já tinha sido respondido em outro lugar.";
	const verb = outcome.decision === "allowed" ? "aprovado" : "negado";
	return outcome.by === "phone" ? `Esse pedido já foi ${verb} pelo celular.` : `Esse pedido já foi ${verb} no computador.`;
}

/** The outcome inside an `ApiError` body (`{ error: { outcome } }`). */
export function conflictOutcome(body: unknown): AgentRequestOutcome | null {
	const outcome = (body as { error?: { outcome?: unknown } } | null)?.error?.outcome;
	if (!outcome || typeof outcome !== "object") return null;
	const value = outcome as Record<string, unknown>;
	if ((value.decision === "allowed" || value.decision === "denied") && (value.by === "phone" || value.by === "desktop")) {
		return {
			requestId: text(value.requestId) ?? "",
			decision: value.decision,
			by: value.by,
			at: text(value.at) ?? "",
		};
	}
	return null;
}
