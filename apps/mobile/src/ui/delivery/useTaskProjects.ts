/**
 * The projects of the task being delivered and what was last read of each.
 * A task of one project has none, and so does a computer whose DCC is older
 * than the list.
 */
import type { DeliveryForge, DeliverySummary, ProjectRead, TaskProject } from "@dcc/mobile-core";
import { useBackend } from "@/backend/session";
import { ApiError } from "@/backend/types";
import { useCallback, useEffect, useState } from "react";

export const deliveryPath = (workspaceId: string) => `/api/v1/mobile/workspaces/${encodeURIComponent(workspaceId)}/delivery`;

export function useTaskProjects(taskId: string) {
	const backend = useBackend();
	/** Null while nobody knows: the task may have other projects. */
	const [projects, setProjects] = useState<TaskProject[] | null>(null);
	const [reads, setReads] = useState<Record<string, ProjectRead | undefined>>({});

	const read = useCallback(
		async (workspaceId: string) => {
			const base = deliveryPath(workspaceId);
			const summary = await backend.request<DeliverySummary>("GET", base);
			const forge = await backend.request<DeliveryForge>("GET", `${base}/forge`, undefined, { timeoutMs: 60_000 }).catch(() => null);
			setReads((current) => ({ ...current, [workspaceId]: { summary, forge } }));
		},
		[backend],
	);

	useEffect(() => {
		let gone = false;
		void (async () => {
			try {
				const list = await backend.request<TaskProject[]>("GET", `${deliveryPath(taskId)}/projects`);
				if (gone) return;
				const several = list.length > 1 ? list : [];
				setProjects(several);
				// The one shown is read by its own screen.
				for (const project of several) if (project.workspaceId !== taskId) void read(project.workspaceId).catch(() => {});
			} catch (err) {
				if (!gone && err instanceof ApiError && (err.status === 404 || err.status === 405)) setProjects([]);
			}
		})();
		return () => {
			gone = true;
		};
	}, [backend, read, taskId]);

	const keep = useCallback((workspaceId: string, next: ProjectRead) => setReads((current) => ({ ...current, [workspaceId]: next })), []);
	return { projects, reads, keep };
}
