/**
 * A thread of a task on a paired machine keeps up with whether the computer
 * reaches it (`docs/mockups/celular-tarefas-na-maquina.html`): the computer
 * says so on its lifecycle stream (`event: machine-lists`), and the thread
 * reads its row again. Its own stream does not say it: that one is the
 * machine's, and it is what goes quiet.
 */
import { useEffect, useRef } from "react";
import { AppState } from "react-native";
import type { Backend } from "../backend/types";

/** Calls `reread` when a paired machine changed, while `machineId` is set. */
export function useMachineReach(backend: Backend, machineId: string | null | undefined, reread: () => void): void {
	const latest = useRef(reread);
	latest.current = reread;
	useEffect(() => {
		if (!machineId) return;
		let timer: ReturnType<typeof setTimeout> | null = null;
		const soon = () => {
			if (timer) return;
			timer = setTimeout(() => {
				timer = null;
				latest.current();
			}, 400);
		};
		const stop = backend.subscribe(() => "/api/v1/events/stream?kinds=lifecycle", {
			onOpen: (reopened) => {
				if (reopened) soon();
			},
			onEvent: (event) => {
				if (event.event === "machine-lists" || event.event === "resync") soon();
			},
		});
		const appState = AppState.addEventListener("change", (state) => {
			if (state === "active") soon();
		});
		return () => {
			if (timer) clearTimeout(timer);
			stop();
			appState.remove();
		};
	}, [backend, machineId]);
}
