/**
 * The person's side of an agent's test, from the phone: answering its card,
 * giving the code DCC types, its pictures and taking the result to the pull
 * request. The computer that runs the test answers each one.
 */
import { testPath, type ProofLook, type ProofPick, type TestAnswer } from "@dcc/mobile-core";
import { ApiError, type Backend } from "./types";

/** The forge takes the pictures and the video one by one. */
const PROOF_TIMEOUT = { timeoutMs: 330_000 };
const LOOK_TIMEOUT = { timeoutMs: 60_000 };
/** A few pages' worth: large ones are not kept for the whole run of the app. */
const KEPT = 40;

const pictures = new Map<string, Promise<string | null>>();

/** Whether the test ended, or asks for something else, since the card was drawn. */
export function isTestGone(error: unknown): boolean {
	return error instanceof ApiError && error.status === 409;
}

/** Its computer runs a DCC from before the phone took part in tests. */
export function isOldComputer(error: unknown): boolean {
	return error instanceof ApiError && (error.status === 404 || error.status === 405);
}

export class TestRunApi {
	constructor(
		private readonly backend: Backend,
		private readonly sessionId: string,
		private readonly testId: string,
	) {}

	private path(action: string): string {
		return testPath(this.sessionId, this.testId, action);
	}

	async answer(answer: TestAnswer): Promise<void> {
		await this.backend.request("POST", this.path("answer"), { answer });
	}

	/** Typed by DCC on the page; kept nowhere, here or there. */
	async code(code: string): Promise<void> {
		await this.backend.request("POST", this.path("code"), { code });
	}

	look(): Promise<ProofLook> {
		return this.backend.request<ProofLook>("POST", this.path("proof"), { act: "look" }, LOOK_TIMEOUT);
	}

	async send(pick: ProofPick, install = false): Promise<void> {
		await this.backend.request("POST", this.path("proof"), { act: "send", pick, install }, PROOF_TIMEOUT);
	}

	async forget(): Promise<void> {
		await this.backend.request("POST", this.path("proof"), { act: "forget" });
	}

	/** Picture `number` as a data URL (0: the video's first one); null when it is gone. */
	picture(number: number, large = false): Promise<string | null> {
		const key = `${this.backend.mode}|${this.testId}|${number}|${large}`;
		const known = pictures.get(key);
		if (known) return known;
		const pending = this.backend
			.request<{ dataUrl?: string }>("GET", this.path(`shots/${number}${large ? "?large=true" : ""}`))
			.then((body) => body?.dataUrl ?? null)
			.catch((error: unknown) => {
				// Offline is not "gone": ask again next time.
				if (!(error instanceof ApiError && error.status === 404)) pictures.delete(key);
				return null;
			});
		pictures.set(key, pending);
		const oldest = pictures.keys().next().value;
		if (pictures.size > KEPT && oldest !== undefined) pictures.delete(oldest);
		return pending;
	}
}
