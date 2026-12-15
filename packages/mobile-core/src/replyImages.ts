/**
 * The pictures in an agent's answer, taken out of its words so the room
 * draws them as thumbnails under the bubble — the desktop's
 * `reply_images.rs` (Synara's `replyImages`): markdown images
 * (`![Depois](/tmp/shot.png)`, a file or an `https` address) and plain
 * links to an image file on the computer (`[Antes](/tmp/before.png)`). The
 * rest stays as written: code, tables, an image inside a link, and a
 * remote address written as a link. The "·" or "," that only stood between
 * pictures goes with them, and so does a line left with nothing but its
 * list marker. Each picture shows once, under the first name it was given.
 *
 * A path from `~/` stays as written: the computer reads it from its home.
 */
import { isImagePath, pathBasename } from "./attachments.ts";

export type ReplyImage = {
	/** A path on the computer (absolute or `~/…`), or an `https` address. */
	src: string;
	/** The words it was given (alt or link text), or the file's name. */
	label: string;
	/** Written as `![..](..)` or `[..](..)`: what goes back if it fails. */
	written: string;
};

export function isRemoteImage(image: ReplyImage): boolean {
	return image.src.startsWith("https://");
}

type Found = { start: number; end: number; image: ReplyImage };

const SEPARATORS = new Set([" ", "·", "•", "|", ",", "–", "—"]);

function codeEnd(line: string, at: number): number | null {
	const close = line.indexOf("`", at + 1);
	return close >= 0 ? close : null;
}

/** The `]` closing a `[` at `open`, skipping escapes and code spans. */
function labelEnd(line: string, open: number): number | null {
	let depth = 0;
	for (let index = open; index < line.length; index++) {
		const c = line[index];
		if (c === "\\") index++;
		else if (c === "`") {
			const close = codeEnd(line, index);
			if (close === null) return null;
			index = close;
		} else if (c === "[") depth++;
		else if (c === "]") {
			depth--;
			if (depth === 0) return index;
		}
	}
	return null;
}

/** `(dest "title")` opening at `open`: the address and the index after `)`. */
function destination(line: string, open: number): [string, number] | null {
	let index = open + 1;
	while (line[index] === " ") index++;
	let dest: string;
	if (line[index] === "<") {
		const close = line.indexOf(">", index + 1);
		if (close < 0) return null;
		dest = line.slice(index + 1, close);
		index = close + 1;
	} else {
		let depth = 0;
		const begin = index;
		for (; index < line.length; index++) {
			const c = line[index]!;
			if (c === "(") depth++;
			else if (c === ")") {
				if (depth === 0) break;
				depth--;
			} else if (/\s/.test(c)) break;
		}
		dest = line.slice(begin, index);
	}
	while (line[index] === " ") index++;
	const quote = line[index];
	if (quote === '"' || quote === "'") {
		const close = line.indexOf(quote, index + 1);
		if (close < 0) return null;
		index = close + 1;
		while (line[index] === " ") index++;
	}
	return line[index] === ")" && dest ? [dest, index + 1] : null;
}

/** A link's text without its markdown. */
function plain(label: string): string {
	let out = "";
	let escaped = false;
	for (const c of label) {
		if (escaped) {
			out += c;
			escaped = false;
		} else if (c === "\\") escaped = true;
		else if (!"*_`~".includes(c)) out += c;
	}
	return out.trim();
}

function percentDecode(text: string): string {
	try {
		return decodeURIComponent(text);
	} catch {
		return text;
	}
}

/** A destination as a file on the computer: absolute, `file://` or `~/`. */
function localPath(dest: string): string | null {
	let path: string;
	if (dest.startsWith("file://")) path = percentDecode(dest.slice("file://".length));
	else if (dest.startsWith("~/")) path = `~/${percentDecode(dest.slice(2))}`;
	else if (dest.startsWith("/") && !dest.startsWith("//")) path = percentDecode(dest);
	else return null;
	// `/tmp/a.png:12` or `#L3` is a place in a file, not a picture to show.
	return isImagePath(path) ? path : null;
}

/** The pictures written on one line, outside its code spans, in order. */
function pictures(line: string): Found[] {
	const found: Found[] = [];
	let index = 0;
	while (index < line.length) {
		const c = line[index];
		if (c === "\\") {
			index += 2;
			continue;
		}
		if (c === "`") {
			const close = codeEnd(line, index);
			if (close === null) return found;
			index = close + 1;
			continue;
		}
		if (c !== "[") {
			index++;
			continue;
		}
		const image = index > 0 && line[index - 1] === "!";
		const start = image ? index - 1 : index;
		// An image inside a link stays as written.
		const linked = image && start > 0 && line[start - 1] === "[";
		const close = labelEnd(line, index);
		if (close === null) {
			index++;
			continue;
		}
		const dest = line[close + 1] === "(" ? destination(line, close + 1) : null;
		if (!dest) {
			index = close + 1;
			continue;
		}
		const [address, end] = dest;
		// A remote picture only when written as one.
		const src = localPath(address) ?? (image && address.startsWith("https://") ? address : null);
		if (src && !linked) {
			const label = plain(line.slice(index + 1, close));
			found.push({ start, end, image: { src, label: label || pathBasename(src), written: line.slice(start, end) } });
		}
		index = end;
	}
	return found;
}

function onlySeparators(text: string): boolean {
	return [...text].every((c) => /\s/.test(c) || "·•|,/–—".includes(c));
}

function trimStartSeparators(text: string): string {
	let index = 0;
	while (index < text.length && SEPARATORS.has(text[index]!)) index++;
	return text.slice(index);
}

function trimEndSeparators(text: string): string {
	let end = text.length;
	while (end > 0 && SEPARATORS.has(text[end - 1]!)) end--;
	return text.slice(0, end);
}

/** A line left with nothing but its list or quote marker. */
function emptyLine(line: string): boolean {
	const rest = line.trimStart().replace(/^[> ]+/, "");
	const marker = /^([-*+]|\d+[.)])/.exec(rest);
	return (marker ? rest.slice(marker[0].length) : rest).trim() === "";
}

/** The line without its pictures, the separators between them gone. */
function without(line: string, found: Found[]): string {
	const pieces: string[] = [];
	let from = 0;
	found.forEach((picture, index) => {
		const gap = line.slice(from, picture.start);
		if (index > 0 && onlySeparators(gap)) {
			// Between two pictures: nothing of it stays.
		} else if (index > 0) pieces.push(trimStartSeparators(gap));
		else pieces.push(trimEndSeparators(gap));
		from = picture.end;
	});
	pieces.push(trimStartSeparators(line.slice(from)));
	let out = "";
	for (const piece of pieces.filter(Boolean)) {
		const joins = /^[.,;:!?)]/.test(piece);
		if (out && !out.endsWith(" ") && !joins) out += " ";
		out += piece;
	}
	return out.trimEnd();
}

/** The answer's words without its pictures, and the pictures in reading order, each once. */
export function splitReplyImages(text: string): { words: string; images: ReplyImage[] } {
	const images: ReplyImage[] = [];
	const lines: string[] = [];
	let fence: string | null = null;
	for (const line of text.split("\n")) {
		const trimmed = line.trimStart();
		if (fence !== null) {
			if (trimmed.startsWith(fence)) fence = null;
			lines.push(line);
			continue;
		}
		if (trimmed.startsWith("```") || trimmed.startsWith("~~~")) {
			fence = /^[`~]+/.exec(trimmed)![0];
			lines.push(line);
			continue;
		}
		const found = trimmed.startsWith("|") ? [] : pictures(line);
		if (found.length === 0) {
			lines.push(line);
			continue;
		}
		const rest = without(line, found);
		for (const picture of found) {
			if (!images.some((image) => image.src === picture.image.src)) images.push(picture.image);
		}
		if (!emptyLine(rest)) lines.push(rest);
	}
	// No more than one blank line where pictures stood.
	const kept: string[] = [];
	let blanks = 0;
	for (const line of lines) {
		if (line.trim() === "") {
			blanks++;
			if (blanks > 1) continue;
		} else blanks = 0;
		kept.push(line);
	}
	return { words: kept.join("\n").trim(), images };
}
