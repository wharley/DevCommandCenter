/**
 * The mascot as the approved mockup draws it, the desktop's own
 * (`apps/native/src/agent/clay.rs`): a clay body (a gradient, a soft
 * highlight and a darker rim) in one of eight colors or ink (the
 * coordinator's, inverted in the dark), eyes that carry the mood, and a
 * badge cut into the corner with the ground's color.
 *
 * The phone's SVG has no noise or blur filters, so the fine grain is left
 * out, the highlight fades through a gradient instead of a blur and asleep
 * drains the color here instead of through a filter. Motion is the
 * caller's: this draws one still frame.
 */

import type { ResidentAgentState } from "./residentAgents.ts";

export type ClayPose = "idle" | "working" | "needsYou" | "done" | "asleep" | "failed";
export type ClayBadge = "running" | "needsYou" | "done" | "asleep" | "failed";

/** The theme's colors: the ground the badge is cut from and the badge's own. */
export type ClayInks = {
	ground: string;
	attention: string;
	success: string;
	failure: string;
	running: string;
	muted: string;
	mutedFg: string;
};

export type ClayLook = {
	shape: string;
	color: string;
	dark: boolean;
	pose: ClayPose;
	badge: ClayBadge | null;
	inks: ClayInks;
};

/** Smaller than this, a mascot holds still. */
export const CLAY_STILL_BELOW = 32;
/** Smaller than this, it wears no badge. */
export const CLAY_BADGE_FROM = 24;

/** The body's color; older names land on the closest of the eight. */
export function clayBase(color: string, dark: boolean): string {
	switch (color) {
		case "ink":
			return dark ? "#ecebe6" : "#2b2a30";
		case "orange":
			return "#f97316";
		case "green":
		case "emerald":
			return "#16a34a";
		case "violet":
			return "#8b5cf6";
		case "red":
		case "pink":
			return "#ef4444";
		case "teal":
		case "cyan":
		case "sky":
			return "#0d9488";
		case "yellow":
		case "amber":
			return "#e3a008";
		case "gray":
			return "#6b7280";
		default:
			return "#3b82f6";
	}
}

/** The body's outline in a 100-unit box and how high its eyes sit. */
function outline(shape: string): [string, number] {
	switch (shape) {
		case "drop":
			return ["M50 8 C60 26 82 42 82 62 A32 32 0 0 1 18 62 C18 42 40 26 50 8 Z", 62];
		case "block":
			return ["M36 16 H64 A22 22 0 0 1 86 38 V64 A22 22 0 0 1 64 86 H36 A22 22 0 0 1 14 64 V38 A22 22 0 0 1 36 16 Z", 50];
		case "ghost":
			return ["M18 50 A32 32 0 0 1 82 50 V84 L71.3 77 L60.7 85 L50 77 L39.3 85 L28.7 77 L18 84 Z", 50];
		case "cat":
			return ["M20 46 L24 14 L40 30 Q50 27 60 30 L76 14 L80 46 Q86 86 50 86 Q14 86 20 46 Z", 55];
		case "cloud":
			return ["M28 82 A18 18 0 0 1 20 48 A22 22 0 0 1 56 28 A21 21 0 0 1 84 50 A17 17 0 0 1 76 82 Z", 58];
		default:
			return [
				"M22 52 A28 28 0 0 1 78 52 V62 Q90 64 93 80 Q85 73 77 75 Q73 88 62 91 Q65 80 58 76 Q50 92 42 76 Q35 80 38 91 Q27 88 23 75 Q15 73 7 80 Q10 64 22 62 Z",
				48,
			];
	}
}

function channels(hex: string): [number, number, number] {
	const value = Number.parseInt(hex.replace("#", ""), 16) || 0;
	return [(value >> 16) & 255, (value >> 8) & 255, value & 255];
}

function hex([r, g, b]: [number, number, number]): string {
	return `#${((1 << 24) + (r << 16) + (g << 8) + b).toString(16).slice(1)}`;
}

/** `color` mixed toward white (`amount` > 0) or black (< 0). */
export function clayShade(color: string, amount: number): string {
	const target = amount < 0 ? 0 : 255;
	const mix = Math.abs(amount);
	return hex(channels(color).map((channel) => Math.round((target - channel) * mix + channel)) as [number, number, number]);
}

/** The color with its saturation at `amount` (the desktop's `saturate`). */
function saturate(color: string, amount: number): string {
	const [r, g, b] = channels(color);
	const gray = 0.2126 * r + 0.7152 * g + 0.0722 * b;
	return hex([r, g, b].map((channel) => Math.round(gray + (channel - gray) * amount)) as [number, number, number]);
}

function eyes(look: ClayLook, at: number): string {
	const ink = look.color === "ink" && look.dark ? "#2b2a30" : "#1c1b22";
	return [39, 61]
		.map((x) => {
			if (look.pose === "done") {
				return `<path d="M${x - 6} ${at + 2} Q${x} ${at - 7} ${x + 6} ${at + 2}" stroke="${ink}" stroke-width="3.6" fill="none" stroke-linecap="round"/>`;
			}
			if (look.pose === "failed") {
				const [left, right] = x < 50 ? [3, -1] : [-1, 3];
				return `<ellipse cx="${x}" cy="${at + 3}" rx="5" ry="4.4" fill="${ink}"/><path d="M${x - 7} ${at - 4 + left} L${x + 7} ${at - 4 + right}" stroke="${ink}" stroke-width="2.6" stroke-linecap="round"/>`;
			}
			if (look.pose === "asleep") {
				return `<path d="M${x - 6} ${at} Q${x} ${at + 5} ${x + 6} ${at}" stroke="${ink}" stroke-width="3.2" fill="none" stroke-linecap="round"/>`;
			}
			const waiting = look.pose === "needsYou";
			const rx = waiting ? 6.6 : 5.6;
			const ry = waiting ? 9 : look.pose === "working" ? 5.4 : 7.6;
			return `<ellipse cx="${x}" cy="${at}" rx="${rx}" ry="${ry}" fill="${ink}"/><circle cx="${x + 1.8}" cy="${at - ry / 2.6}" r="${waiting ? 2.3 : 1.9}" fill="#fff" fill-opacity="0.95"/>`;
		})
		.join("");
}

function badge(mark: ClayBadge, inks: ClayInks): string {
	const disc = (fill: string, r: number) =>
		`<circle cx="84" cy="84" r="${r}" fill="${fill}" stroke="${inks.ground}" stroke-width="5"/>`;
	switch (mark) {
		case "running":
			return disc(inks.running, 9);
		case "needsYou":
			return `${disc(inks.attention, 13)}<rect x="82.2" y="76" width="3.6" height="10" rx="1.8" fill="#111"/><circle cx="84" cy="90.6" r="2.1" fill="#111"/>`;
		case "done":
			return `${disc(inks.success, 13)}<path d="M78 84.5 L82.5 89 L90 80" stroke="#fff" stroke-width="3.4" fill="none" stroke-linecap="round" stroke-linejoin="round"/>`;
		case "failed":
			return `${disc(inks.failure, 13)}<path d="M79 79 L89 89 M89 79 L79 89" stroke="#fff" stroke-width="3.2" stroke-linecap="round"/>`;
		case "asleep":
			return `${disc(inks.muted, 13)}<path d="M87 76 A8.5 8.5 0 1 0 91 89 A7 7 0 1 1 87 76 Z" fill="${inks.mutedFg}"/>`;
	}
}

/**
 * What a drawing holds: `all` of it, or one layer of a moving mascot — the
 * `shadow` under it and the `badge` over its corner stay while the `body`
 * moves between them.
 */
export type ClayLayer = "all" | "shadow" | "body" | "badge";

/** One still frame of the mascot, drawn at `size` (the badge from 24). */
export function clayMascotSvg(look: ClayLook, size: number, layer: ClayLayer = "all"): string {
	const [path, eyeY] = outline(look.shape);
	const asleep = look.pose === "asleep";
	const raw = clayBase(look.color, look.dark);
	const base = asleep ? saturate(raw, 0.35) : raw;
	const inkDark = look.color === "ink" && look.dark;
	const light = clayShade(base, inkDark ? -0.02 : 0.42);
	const deep = clayShade(base, inkDark ? -0.35 : -0.32);
	const shine = look.color === "ink" && !look.dark ? 0.18 : 0.38;
	const zz =
		asleep && size >= 48
			? `<path d="M76 14h7l-7 8h7M87 4h5l-5 6h5" fill="none" stroke="${look.inks.mutedFg}" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/>`
			: "";
	const corner = look.badge && size >= CLAY_BADGE_FROM ? badge(look.badge, look.inks) : "";
	const shadow = `<ellipse cx="50" cy="94" rx="27" ry="4.2" fill="#000" fill-opacity="0.13"/>`;
	const open = `<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100">`;
	if (layer === "shadow") return `${open}${shadow}</svg>`;
	if (layer === "badge") return `${open}${corner}</svg>`;
	return `${open}<defs><radialGradient id="g" cx="0.34" cy="0.28" r="0.78"><stop offset="0" stop-color="${light}"/><stop offset="0.5" stop-color="${base}"/><stop offset="1" stop-color="${deep}"/></radialGradient><radialGradient id="h" cx="0.5" cy="0.5" r="0.5"><stop offset="0" stop-color="#fff" stop-opacity="${shine}"/><stop offset="0.6" stop-color="#fff" stop-opacity="${(shine * 0.45).toFixed(3)}"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></radialGradient><clipPath id="c"><path d="${path}"/></clipPath></defs>${layer === "all" ? shadow : ""}<g${asleep ? ' opacity="0.78"' : ""}><path d="${path}" fill="url(#g)"/><g clip-path="url(#c)"><ellipse cx="36" cy="30" rx="19" ry="13" fill="url(#h)"/><path d="${path}" fill="none" stroke="#000" stroke-opacity="0.14" stroke-width="5"/></g>${eyes(look, eyeY)}${zz}</g>${layer === "all" ? corner : ""}</svg>`;
}

/** How an agent of the phone's list looks: the desktop's `Mood::pose`. */
export function clayPoseOf(state: ResidentAgentState): { pose: ClayPose; badge: ClayBadge | null } {
	switch (state) {
		case "needsYou":
			return { pose: "needsYou", badge: "needsYou" };
		case "working":
			return { pose: "working", badge: "running" };
		case "watching":
			return { pose: "idle", badge: null };
		case "asleep":
			return { pose: "asleep", badge: "asleep" };
	}
}
