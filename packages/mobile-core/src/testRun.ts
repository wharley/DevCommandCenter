/**
 * An agent's test of what it did, as a person would do it
 * (`crates/dcc-core/src/domain/test_run.rs`): the record each
 * `test_run_updated` event carries whole, and what the phone's card says of
 * it. The last record of a test wins.
 */
import { t } from "./labels.ts";

export type TestPhase =
	| "asking"
	| "running"
	| "needs_person"
	| "passed"
	| "failed"
	| "blocked"
	| "declined"
	| "stopped";
export type TestFlowStatus = "pending" | "passed" | "failed" | "blocked";
export type TestCode = "none" | "asked" | "typing" | "refused";
export type TestProofState = "none" | "waiting" | "sent" | "failed" | "old_cli";

export type ProofPick = { shots: number[]; video: boolean; language?: "pt" | "en" };

export type TestRun = {
	id: string;
	phase: TestPhase;
	environment: string;
	url: string;
	command: string;
	production: boolean;
	unasked: boolean;
	account: string;
	signIn: string;
	deploy: { state: string; note: string; link: string };
	flows: Array<{ name: string; status: TestFlowStatus; note: string }>;
	notTested: string[];
	needs: string;
	code: TestCode;
	/** The page it waits on can be opened on the phone. */
	phonePage: boolean;
	commit: string;
	shots: number;
	video: { state: string; seconds: number };
	proof: { state: TestProofState; number: number; url: string; error: string; pick: ProofPick };
	attempt: number;
};

export type TestAnswer = "start" | "decline" | "done" | "stop";

/** Where a result would go (`act: "look"`); number 0: no pull request yet. */
export type ProofLook = { number: number; repository: string; private: boolean };

/** A failed test is fixed and run again at most this many times. */
export const MAX_TEST_RETRIES = 2;
export const MIN_CODE_CHARS = 4;
export const MAX_CODE_CHARS = 10;

type Fields = Record<string, unknown>;
const fields = (value: unknown): Fields => (value && typeof value === "object" ? (value as Fields) : {});
const text = (value: unknown): string => (typeof value === "string" ? value : "");
const count = (value: unknown): number => (typeof value === "number" && value > 0 ? value : 0);

/** The record of an event, whatever version of the computer wrote it. */
export function readTestRun(value: unknown): TestRun | null {
	const run = fields(value);
	const id = text(run.id);
	if (!id) return null;
	const deploy = fields(run.deploy);
	const video = fields(run.video);
	const proof = fields(run.proof);
	const pick = fields(proof.pick);
	return {
		id,
		phase: (text(run.phase) || "asking") as TestPhase,
		environment: text(run.environment),
		url: text(run.url),
		command: text(run.command),
		production: run.production === true,
		unasked: run.unasked === true,
		account: text(run.account),
		signIn: text(run.signIn) || "person",
		deploy: { state: text(deploy.state) || "none", note: text(deploy.note), link: text(deploy.link) },
		flows: (Array.isArray(run.flows) ? run.flows : []).map((flow) => {
			const one = fields(flow);
			return { name: text(one.name), status: (text(one.status) || "pending") as TestFlowStatus, note: text(one.note) };
		}),
		notTested: (Array.isArray(run.notTested) ? run.notTested : []).map(text).filter(Boolean),
		needs: text(run.needs),
		code: (text(run.code) || "none") as TestCode,
		phonePage: run.phonePage === true,
		commit: text(run.commit),
		shots: count(run.shots),
		video: { state: text(video.state) || "none", seconds: count(video.seconds) },
		proof: {
			state: (text(proof.state) || "none") as TestProofState,
			number: count(proof.number),
			url: text(proof.url),
			error: text(proof.error),
			pick: {
				shots: (Array.isArray(pick.shots) ? pick.shots : []).filter((one): one is number => typeof one === "number"),
				video: pick.video === true,
			},
		},
		attempt: count(run.attempt) || 1,
	};
}

export function testIsOpen(phase: TestPhase): boolean {
	return phase === "asking" || phase === "running" || phase === "needs_person";
}

/** Waiting for the person now. */
export function testWaits(phase: TestPhase): boolean {
	return phase === "asking" || phase === "needs_person";
}

/** Whether this result can be taken to a pull request (`TestRun::can_prove`). */
export function canProve(run: TestRun, outdated: boolean): boolean {
	return (run.phase === "passed" || run.phase === "failed") && !outdated && run.proof.state !== "sent";
}

/** "localhost:3000/entrar": where it opens, with no scheme nor query. */
export function testAddress(run: TestRun): string {
	const [plain = ""] = run.url.replace(/^https?:\/\//, "").split(/[?#]/);
	return plain.replace(/\/+$/, "");
}

const shortCommit = (run: TestRun) => run.commit.slice(0, 7);

/** "VPS Hostinger · Local · commit 6d6a5c1". */
export function testOrigin(run: TestRun, machine: string | null): string {
	const commit = shortCommit(run);
	return [machine ?? "", run.environment, commit ? t("testRun.commit", { commit }) : ""].filter(Boolean).join(" · ");
}

/** Where the test the person is asked about would run. */
export function testPlace(run: TestRun, machine: string | null): string {
	// A published address is only known after the OK.
	const at =
		!run.url && !run.command && run.commit
			? t("testRun.ofCommit", { commit: shortCommit(run) })
			: testAddress(run);
	const where = [run.environment, at].filter(Boolean).join(" · ");
	return machine ? `${where}, em ${machine}` : where;
}

/** The facts the person agrees to, in the card's order. */
export function testFacts(run: TestRun, machine: string | null): Array<{ name: string; value: string; code?: boolean }> {
	const alone = run.signIn !== "person";
	const asks = alone
		? run.unasked
			? t("testRun.willAskUnasked")
			: t("testRun.willAskAlone")
		: run.unasked
			? t("testRun.willAskOnceUnasked")
			: t("testRun.willAskText");
	const facts: Array<{ name: string; value: string; code?: boolean }> = [
		{ name: t("testRun.where"), value: testPlace(run, machine) },
	];
	if (run.command) facts.push({ name: t("testRun.runs"), value: run.command, code: true });
	if (run.flows.length > 0) facts.push({ name: t("testRun.willTest"), value: run.flows.map((flow) => flow.name).join(", ") });
	if (run.account) {
		facts.push({
			name: t("testRun.account"),
			value: `${run.account} · ${t(alone ? "testRun.accountAlone" : "testRun.accountOnce")}`,
		});
	}
	if (run.unasked) facts.push({ name: t("testRun.unaskedShort"), value: t("testRun.unasked") });
	facts.push({ name: t("testRun.willAsk"), value: asks });
	return facts;
}

/** Why there was no page to test, when the deploy is what stopped it. */
export function deployProblem(run: TestRun): string | null {
	if (run.deploy.state === "missing") return t("testRun.deployMissing");
	if (run.deploy.state !== "failed") return null;
	return [t("testRun.deployFailed"), run.deploy.note].filter(Boolean).join(" · ");
}

/** "0:22". */
export function clipLength(seconds: number): string {
	return `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;
}

/** A code as it is typed or pasted ("123 456", "AB-1234"), only what counts. */
export function plainCode(typed: string): string {
	return typed.replace(/[^0-9a-z]/gi, "").slice(0, MAX_CODE_CHARS);
}

/** The card's routes: they name the session, so a machine's test reaches its machine. */
export function testPath(sessionId: string, testId: string, action: string): string {
	return `/api/v1/mobile/sessions/${encodeURIComponent(sessionId)}/tests/${encodeURIComponent(testId)}/${action}`;
}
