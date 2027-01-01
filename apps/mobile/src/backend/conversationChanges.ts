/** The thread changed what the home lists of a conversation (it became a project, it was concluded). */
const listeners = new Set<() => void>();

export function conversationChanged(): void {
	for (const listener of [...listeners]) listener();
}

export function onConversationChanged(listener: () => void): () => void {
	listeners.add(listener);
	return () => {
		listeners.delete(listener);
	};
}
