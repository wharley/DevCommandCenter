/**
 * Effort as the desktop's composer handles it (`composer_settings.rs`):
 * each model lists the levels it takes; a pick it does not take falls to the
 * nearest one below, else above; with no pick the level is "medium".
 */
import type { CatalogModel } from "./catalog.ts";

export const DEFAULT_EFFORT = "medium";
const DEFAULT_LEVELS = ["low", "medium", "high"];

const RANK: Record<string, number> = { minimal: 0, low: 1, balanced: 2, medium: 2, high: 3, xhigh: 4, max: 5 };
const rank = (level: string) => RANK[level] ?? 2;

const LABELS: Record<string, string> = {
	minimal: "Mínimo",
	low: "Baixo",
	balanced: "Médio",
	medium: "Médio",
	high: "Alto",
	xhigh: "Muito alto",
	max: "Máximo",
};

export function effortLabel(level: string): string {
	return LABELS[level] ?? level;
}

/** The levels the picker offers for a model, lowest first. */
export function effortLevels(model: CatalogModel | null | undefined): string[] {
	const levels = model?.effortLevels?.length ? model.effortLevels : DEFAULT_LEVELS;
	return [...levels].sort((a, b) => rank(a) - rank(b));
}

/** `clampEffort`: the level itself, else the nearest supported below, else above. */
export function clampEffort(effort: string | null | undefined, levels: string[]): string {
	const wanted = effort ?? DEFAULT_EFFORT;
	if (levels.length === 0) return wanted;
	if (levels.includes(wanted)) return wanted;
	const sorted = [...levels].sort((a, b) => rank(a) - rank(b));
	const target = rank(wanted);
	const below = [...sorted].reverse().find((level) => rank(level) <= target);
	return below ?? sorted.find((level) => rank(level) >= target) ?? sorted[0]!;
}
