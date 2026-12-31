import { describe, expect, it } from "vitest";
import { joinTouches, pageLift, pagePath, pagePoint, type PageTouch, typingTouches } from "./testPage.ts";

const view = { width: 400, height: 600 };

describe("a test's page on the phone", () => {
	it("asks for what is new, at the phone's size", () => {
		expect(pagePath("s 1", "test-1", { after: 7, screen: "a", size: { width: 390, height: 560 } })).toBe(
			"/api/v1/mobile/sessions/s%201/tests/test-1/page?after=7&width=390&height=560&screen=a",
		);
		expect(pagePath("s", "t")).toBe("/api/v1/mobile/sessions/s/tests/t/page");
	});

	it("puts a finger where it lands on the page", () => {
		expect(pagePoint({ x: 100, y: 300 }, view, { width: 400, height: 600 })).toEqual({ x: 100, y: 300 });
		// The computer's size, before the page took the phone's.
		const wide = { width: 1200, height: 900 };
		expect(pagePoint({ x: 200, y: 150 }, view, wide)).toEqual({ x: 600, y: 450 });
		expect(pagePoint({ x: 200, y: 400 }, view, wide)).toBeNull();
	});

	it("lifts the page only when the keyboard covers the field", () => {
		const page = { width: 400, height: 600 };
		expect(pageLift(100, view, 250, page)).toBe(0);
		expect(pageLift(500, view, 250, page)).toBe(166);
		expect(pageLift(5000, view, 250, page)).toBe(250);
		expect(pageLift(500, view, 0, page)).toBe(0);
	});

	it("sends only what typing changed", () => {
		const erase = { type: "key", key: "Backspace" };
		expect(typingTouches("ana", "ana@")).toEqual([{ type: "text", text: "@" }]);
		expect(typingTouches("ana", "an")).toEqual([erase]);
		expect(typingTouches("voçe", "você")).toEqual([erase, erase, { type: "text", text: "cê" }]);
		expect(typingTouches("a", "a")).toEqual([]);
		expect(typingTouches("oi 👍🏽", "oi ")).toEqual([erase]);
	});

	it("joins what waits without changing its order", () => {
		const scroll = (dy: number): PageTouch => ({ type: "scroll", x: 1, y: 1, dx: 0, dy });
		let waiting: PageTouch[] = [];
		for (const next of [scroll(10), scroll(5), { type: "text", text: "a" }, { type: "text", text: "b" }, scroll(1)] as PageTouch[]) {
			waiting = joinTouches(waiting, next);
		}
		expect(waiting).toEqual([scroll(15), { type: "text", text: "ab" }, scroll(1)]);
	});
});
