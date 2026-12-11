/** Which page the home opens on, remembered on this phone: the team first. */
import { getItem, setItem } from "../backend/secureStorage";

export type HomePage = "team" | "tasks";

const KEY = "dcc.home.page";

export function loadHomePage(): Promise<HomePage> {
	return getItem(KEY)
		.catch(() => null)
		.then((value) => (value === "tasks" ? "tasks" : "team"));
}

export function saveHomePage(page: HomePage): void {
	void setItem(KEY, page).catch(() => {});
}
