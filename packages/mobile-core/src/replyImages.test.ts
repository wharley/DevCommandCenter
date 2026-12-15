import { describe, expect, it } from "vitest";
import { isRemoteImage, splitReplyImages } from "./replyImages.ts";

const srcs = (text: string) => splitReplyImages(text).images.map((image) => image.src);

describe("splitReplyImages (the desktop's reply_images.rs)", () => {
	it("takes the pictures out with the marks between them", () => {
		const { words, images } = splitReplyImages(
			"O rodapé cobria o botão.\n\n[Antes](/tmp/antes-se.png) · ![Depois](</tmp/depois se.png>)\n\nPronto.",
		);
		expect(words).toBe("O rodapé cobria o botão.\n\nPronto.");
		expect(images.map((image) => image.src)).toEqual(["/tmp/antes-se.png", "/tmp/depois se.png"]);
		expect(images[0]!.label).toBe("Antes");
		expect(images[1]!.written).toBe("![Depois](</tmp/depois se.png>)");
	});

	it("keeps the sentence around a picture", () => {
		const { words, images } = splitReplyImages("Veja ![tela](file:///tmp/a%20b.png), ficou certo.");
		expect(words).toBe("Veja ficou certo.");
		expect(images[0]!.src).toBe("/tmp/a b.png");
		expect(splitReplyImages("- ![x](/tmp/x.png)\n- segue").words).toBe("- segue");
		expect(srcs("[print](~/Desktop/print.png)")).toEqual(["~/Desktop/print.png"]);
	});

	it("leaves code, tables, remote links and linked images as written", () => {
		for (const text of [
			"```md\n![a](/tmp/a.png)\n```",
			"`![a](/tmp/a.png)`",
			"| a | ![b](/tmp/b.png) |",
			"[print](https://x.dev/shot.png)",
			"[![badge](https://x.dev/b.svg)](https://x.dev)",
			"[relatório](/tmp/relatorio.pdf)",
			"[código](src/app.rs:12)",
			"![relativa](docs/a.png)",
		]) {
			expect(splitReplyImages(text), text).toEqual({ words: text, images: [] });
		}
	});

	it("shows a remote picture written as one, and each picture once", () => {
		const { words, images } = splitReplyImages("![Pro](https://x.dev/pro.png)\n\n![](/tmp/a.png) e de novo [a](/tmp/a.png)");
		expect(words).toBe("e de novo");
		expect(images.map((image) => image.src)).toEqual(["https://x.dev/pro.png", "/tmp/a.png"]);
		expect(isRemoteImage(images[0]!)).toBe(true);
		expect(images[1]!.label).toBe("a.png");
	});
});
