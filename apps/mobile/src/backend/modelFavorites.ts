/**
 * Models starred in the picker, on this phone (`provider:model`). Kept with
 * the other small preferences in the Keychain/Keystore store.
 */
import { useEffect, useState } from "react";
import { getItem, setItem } from "./secureStorage";

const KEY = "dcc.modelFavorites";
let memory: string[] | null = null;
const listeners = new Set<(next: string[]) => void>();

export const favoriteKey = (providerId: string, modelId: string) => `${providerId}:${modelId}`;

async function load(): Promise<string[]> {
	if (memory) return memory;
	const stored = await getItem(KEY).catch(() => null);
	try {
		const parsed: unknown = stored ? JSON.parse(stored) : [];
		memory = Array.isArray(parsed) ? parsed.filter((item): item is string => typeof item === "string") : [];
	} catch {
		memory = [];
	}
	return memory;
}

export function useModelFavorites() {
	const [favorites, setFavorites] = useState<string[]>(memory ?? []);
	useEffect(() => {
		let alive = true;
		void load().then((value) => alive && setFavorites(value));
		listeners.add(setFavorites);
		return () => {
			alive = false;
			listeners.delete(setFavorites);
		};
	}, []);
	const toggle = (key: string) => {
		const current = memory ?? favorites;
		const next = current.includes(key) ? current.filter((item) => item !== key) : [...current, key];
		memory = next;
		for (const listener of listeners) listener(next);
		void setItem(KEY, JSON.stringify(next)).catch(() => {});
	};
	return { favorites, toggle };
}
