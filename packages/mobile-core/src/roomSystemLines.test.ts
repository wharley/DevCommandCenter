import { describe, expect, it } from "vitest";
import { recommendedOption, shownOptionLabel, systemLine, systemLineText } from "./roomSystemLines.ts";

describe("the conversation's quiet lines", () => {
	it("reads a pass, an automatic one and a chain's return", () => {
		const passed = systemLine("↪ Frontend → QA: testa o botão\n\nWhat Frontend said in the team room:\n…");
		expect(passed).toEqual({ kind: "called", from: "Frontend", to: "QA", automatic: false });
		expect(systemLineText(passed!)).toEqual({ name: "QA", text: "foi chamado por Frontend" });
		const auto = systemLine("↪ Frontend → QA: testa\n\nPassed on automatically by DCC, chain step 1\nAnswer passed on: k1");
		expect(systemLineText(auto!).text).toBe("foi chamado por Frontend · automático");
		const back = systemLine("↪ Frontend → Coordenador: returned\n\nReturned by DCC at the end of the chain.\nWhat you passed…");
		expect(systemLineText(back!)).toEqual({ name: "Frontend", text: "devolveu para Coordenador" });
	});

	it("reads DCC's note that a task shipped, and leaves the person's words alone", () => {
		const shipped = systemLine('[DCC] Delivered "Botão de pagar" (#212): live.\n\nThis is DCC…');
		expect(shipped).toEqual({ kind: "shipped", title: "Botão de pagar", state: "live" });
		expect(systemLineText(systemLine('[DCC] Delivered "X" (#2): deploy failed.')!).text).toBe(
			"Entrega · X · mesclado, mas o deploy falhou",
		);
		expect(systemLine('[DCC] Delivered "X" (#2): merged.')).toMatchObject({ state: "merged" });
		expect(systemLine("Arruma o botão de pagar")).toBeNull();
	});

	it("picks the recommended answer, else the first", () => {
		expect(recommendedOption([{ label: "Só Safari" }, { label: "Chrome e Safari (Recommended)" }])).toBe(1);
		expect(recommendedOption([{ label: "A" }, { label: "B" }])).toBe(0);
		expect(recommendedOption([])).toBeNull();
		expect(shownOptionLabel("Chrome e Safari (Recommended)")).toBe("Chrome e Safari");
		expect(shownOptionLabel("Sim (recomendado)")).toBe("Sim");
		expect(shownOptionLabel("Só Safari")).toBe("Só Safari");
	});
});
