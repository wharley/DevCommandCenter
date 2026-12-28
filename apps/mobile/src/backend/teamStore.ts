/** The computer whose team was last picked, remembered on this phone (null: the desktop). */
import { deleteItem, getItem, setItem } from "./secureStorage";

const KEY = "dcc.home.team";

export function loadTeamComputer(): Promise<string | null> {
	return getItem(KEY).catch(() => null);
}

export function saveTeamComputer(id: string | null): void {
	void (id ? setItem(KEY, id) : deleteItem(KEY)).catch(() => {});
}
