import { describe, expect, it } from "vitest";
import { clampEffort, effortLabel, effortLevels } from "./effort.ts";

describe("effort", () => {
	it("clamps like the desktop", () => {
		expect(clampEffort("xhigh", ["low", "medium", "high"])).toBe("high");
		expect(clampEffort("minimal", ["low", "high"])).toBe("low");
		expect(clampEffort(null, ["low", "medium", "high", "max"])).toBe("medium");
		expect(clampEffort("high", ["low", "high"])).toBe("high");
	});

	it("orders levels and names them", () => {
		expect(effortLevels({ id: "m", label: "m", effortLevels: ["high", "low", "max"] })).toEqual(["low", "high", "max"]);
		expect(effortLevels(null)).toEqual(["low", "medium", "high"]);
		expect(effortLabel("xhigh")).toBe("Muito alto");
	});
});
