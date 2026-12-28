/** The request being written on the home, kept on this phone until it is sent. */
import { deleteItem, getItem, setItem } from "./secureStorage";

const KEY = "dcc.newTask.draft";

export function loadDraft(): Promise<string> {
	return getItem(KEY).then((text) => text ?? "", () => "");
}

export function saveDraft(text: string): void {
	void (text.trim() ? setItem(KEY, text) : deleteItem(KEY)).catch(() => {});
}
