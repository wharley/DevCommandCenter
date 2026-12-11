/**
 * The conversation's quiet lines, as the desktop reads them
 * (`room_items.rs`, `room_handoff.rs`, `room_shipped.rs`): a message one
 * agent passed to another is "→ QA foi chamado por Frontend", a chain's
 * result going back is "→ Frontend devolveu para Coordenador", and DCC's
 * note that a task shipped is "Entrega · … · mesclado". The marks are
 * `dcc_core`'s (`team_room::HANDOFF_MARK`, `agent_chain`, `task_shipped`).
 *
 * The question's quick answers too (`room_question_keys.rs`): the
 * recommended option is the one whose label says so, else the first.
 */

import { t } from "./labels.ts";

const HANDOFF_MARK = "↪ ";
const ANSWER_LINE = "Answer passed on: ";
const RETURN_LINE = "Returned by DCC at the end of the chain.";
const SHIPPED_MARK = "[DCC] Delivered";

export type SystemLine =
	| { kind: "called"; from: string; to: string; automatic: boolean }
	| { kind: "returned"; from: string; to: string }
	| { kind: "shipped"; title: string; state: "live" | "merged" | "deployFailed" };

/** `↪ Dev → Suporte: …` as `[Dev, Suporte]`. */
function handoffNames(heading: string): [string, string] {
	const rest = heading.slice(HANDOFF_MARK.length);
	const colon = rest.indexOf(": ");
	const names = colon >= 0 ? rest.slice(0, colon) : rest;
	const arrow = names.indexOf(" → ");
	return arrow >= 0 ? [names.slice(0, arrow).trim(), names.slice(arrow + 3).trim()] : [names.trim(), ""];
}

/** A line the person did not write, as its quiet system line; null for their words. */
export function systemLine(text: string): SystemLine | null {
	if (text.startsWith(HANDOFF_MARK)) {
		const lines = text.split("\n");
		const [from, to] = handoffNames(lines[0] ?? "");
		if (lines.includes(RETURN_LINE)) return { kind: "returned", from, to };
		const automatic = lines.some((line) => line.startsWith(ANSWER_LINE));
		return { kind: "called", from, to, automatic };
	}
	if (text.startsWith(SHIPPED_MARK)) {
		const first = (text.slice(SHIPPED_MARK.length).split("\n")[0] ?? "").trim();
		const match = /^"(.*)" \(.*\): (.*?)\.?$/.exec(first);
		if (!match) return null;
		const [, title = "", said = ""] = match;
		const state = said === "live" ? "live" : said === "deploy failed" ? "deployFailed" : "merged";
		return { kind: "shipped", title, state };
	}
	return null;
}

/** Who the line is about (its face) and what it says after the name (`agents.room.sys.*`). */
export function systemLineText(line: SystemLine): { name: string; text: string } {
	switch (line.kind) {
		case "called": {
			const called = t("agents.room.sys.called", { from: line.from });
			return { name: line.to, text: line.automatic ? `${called} · ${t("agents.room.handoff.automatic")}` : called };
		}
		case "returned":
			return { name: line.from, text: t("agents.room.sys.returned", { to: line.to }) };
		case "shipped":
			return { name: "", text: t(`agents.room.shipped.${line.state}`, { task: line.title }) };
	}
}

const MARKS = ["(recommended)", "(recomendado)", "(recomendada)", "(recomendação)"];

function markAt(label: string): [number, number] | null {
	const lower = label.toLowerCase();
	for (const mark of MARKS) {
		const at = lower.indexOf(mark);
		if (at >= 0) return [at, mark.length];
	}
	return null;
}

/** Which option is recommended: the one marked, else the first; null with none. */
export function recommendedOption(options: readonly { label: string }[]): number | null {
	if (options.length === 0) return null;
	const marked = options.findIndex((option) => markAt(option.label) !== null);
	return marked >= 0 ? marked : 0;
}

/** The label as shown, its mark left out (the "recomendado" tag says it). */
export function shownOptionLabel(label: string): string {
	const mark = markAt(label);
	return mark ? `${label.slice(0, mark[0])}${label.slice(mark[0] + mark[1])}`.replace(/\s+/g, " ").trim() : label;
}
