/**
 * The machines this phone reaches by itself and each computer's last lists,
 * so the app opens with the desktop off. Addresses are in the Keychain /
 * Keystore with the pairing; the lists, in the app's own folder.
 */
import { File, Paths } from "expo-file-system";
import type { ComputerStore, MachineAddress } from "./computers";
import { deleteItem, getItem, setItem } from "./secureStorage";

const MACHINES_KEY = "dcc.machines.v1";

function listsFile(): File {
	return new File(Paths.document, "computer-lists.json");
}

export const computerStore: ComputerStore = {
	async loadMachines() {
		const raw = await getItem(MACHINES_KEY);
		return raw ? (JSON.parse(raw) as MachineAddress[]) : [];
	},
	saveMachines: (machines) => setItem(MACHINES_KEY, JSON.stringify(machines)),
	async loadLists() {
		const file = listsFile();
		return file.exists ? (JSON.parse(await file.text()) as Record<string, unknown>) : {};
	},
	async saveLists(lists) {
		listsFile().write(JSON.stringify(lists));
	},
	async clear() {
		await deleteItem(MACHINES_KEY);
		const file = listsFile();
		if (file.exists) file.delete();
	},
};
