/**
 * The machines this phone reaches by itself and each computer's last lists,
 * so the app opens with the desktop off. Addresses are in the Keychain /
 * Keystore with the pairing; the lists, in the app's own folder.
 */
import { File, Paths } from "expo-file-system";
import type { ComputerStore, Known } from "./computers";
import { deleteItem, getItem, setItem } from "./secureStorage";

const KNOWN_KEY = "dcc.computers.v1";

function listsFile(): File {
	return new File(Paths.document, "computer-lists.json");
}

export const computerStore: ComputerStore = {
	async loadKnown() {
		const raw = await getItem(KNOWN_KEY);
		return raw ? (JSON.parse(raw) as Known) : null;
	},
	saveKnown: (known) => setItem(KNOWN_KEY, JSON.stringify(known)),
	async loadLists() {
		const file = listsFile();
		return file.exists ? (JSON.parse(await file.text()) as Record<string, unknown>) : {};
	},
	async saveLists(lists) {
		listsFile().write(JSON.stringify(lists));
	},
	async clear() {
		await deleteItem(KNOWN_KEY);
		const file = listsFile();
		if (file.exists) file.delete();
	},
};
