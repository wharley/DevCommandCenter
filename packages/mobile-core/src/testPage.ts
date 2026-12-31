/**
 * A waiting test's page shown on the phone (`crates/dcc-server/src/test_page.rs`):
 * where a finger lands on it, how far it scrolls, and what typing sends.
 */
import { testPath } from "./testRun.ts";

export type PageKey = "Enter" | "Backspace" | "Tab";

export type PageTouch =
	| { type: "tap"; x: number; y: number }
	| { type: "scroll"; x: number; y: number; dx: number; dy: number }
	| { type: "text"; text: string }
	| { type: "key"; key: PageKey }
	| { type: "choose"; index: number };

/** The page's picture, and the size it has in the page's own pixels. */
export type PagePicture = { data: string; width: number; height: number };

/** What changed since the `rev` asked for; no picture when it is the same. */
export type PageLook = {
	rev: number;
	/** Host and path, never the query. */
	address: string;
	secure: boolean;
	loading: boolean;
	picture?: PagePicture;
};

/** The field a tap landed on; `frame`: inside another site's frame, unknown. */
export type PageField = { kind: "text" | "password" | "email" | "number" | "frame"; bottom: number };

export type PageOption = { label: string; disabled: boolean; index: number };

export type PageAnswer = {
	select?: { options: PageOption[]; selected: number };
	field?: PageField | null;
};

export type Size = { width: number; height: number };
export type Point = { x: number; y: number };

export function pagePath(sessionId: string, testId: string, look?: { after: number; screen: string; size: Size }): string {
	const path = testPath(sessionId, testId, "page");
	return look ? `${path}?after=${look.after}&width=${look.size.width}&height=${look.size.height}&screen=${encodeURIComponent(look.screen)}` : path;
}

/** The picture fits the view's width, from the top. */
export function pageScale(view: Size, page: Size): number {
	return page.width > 0 && page.height > 0 ? Math.min(view.width / page.width, view.height / page.height) : 1;
}

/** The page's point under a finger; null outside the picture. */
export function pagePoint(at: Point, view: Size, page: Size): Point | null {
	const scale = pageScale(view, page);
	const left = (view.width - page.width * scale) / 2;
	const x = (at.x - left) / scale;
	const y = at.y / scale;
	if (x < 0 || y < 0 || x >= page.width || y >= page.height) return null;
	return { x: Math.round(x), y: Math.round(y) };
}

/** How far up the page goes so a field ending at `bottom` shows over the keyboard. */
export function pageLift(bottom: number, view: Size, covered: number, page: Size): number {
	const room = 16;
	const end = Math.min(bottom * pageScale(view, page) + room, view.height);
	return Math.max(0, Math.min(end - (view.height - covered), covered));
}

type Part = { segment: string };
type Splitter = { segment(text: string): Iterable<Part> };
const splitter: Splitter | null = (() => {
	const found = (Intl as unknown as { Segmenter?: new (locale?: string, options?: object) => Splitter }).Segmenter;
	return found ? new found(undefined, { granularity: "grapheme" }) : null;
})();

/** Characters as a person counts them, so half an emoji never goes alone. */
function characters(text: string): string[] {
	return splitter ? Array.from(splitter.segment(text), (part) => part.segment) : Array.from(text);
}

/** What turns the text before into the text now on the page: erase, then type. */
export function typingTouches(before: string, now: string): PageTouch[] {
	const had = characters(before);
	const has = characters(now);
	let same = 0;
	while (same < had.length && same < has.length && had[same] === has[same]) same += 1;
	const touches: PageTouch[] = had.slice(same).map(() => ({ type: "key", key: "Backspace" }));
	const typed = has.slice(same).join("");
	if (typed) touches.push({ type: "text", text: typed });
	return touches;
}

/** Joins what waits to be sent: scrolls at one place add up, typing runs together. */
export function joinTouches(waiting: PageTouch[], next: PageTouch): PageTouch[] {
	const last = waiting[waiting.length - 1];
	if (last?.type === "scroll" && next.type === "scroll") {
		return [...waiting.slice(0, -1), { ...last, dx: last.dx + next.dx, dy: last.dy + next.dy }];
	}
	if (last?.type === "text" && next.type === "text") {
		return [...waiting.slice(0, -1), { type: "text", text: last.text + next.text }];
	}
	return [...waiting, next];
}
