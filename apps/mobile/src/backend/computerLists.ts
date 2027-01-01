/**
 * The home's lists while the desktop does not answer: each machine's own
 * rows, read from it directly, with the desktop's last ones marked away. The
 * desktop joins them the same way while it is on
 * (`http_api/machine_join.rs`), so the screens see one shape.
 */
import type { ListRoute } from "./computerRoutes";

type Row = Record<string, unknown>;

/** A machine's answer: fresh, or its last one (`away`). */
export type MachineAnswer = {
	id: string;
	name: string;
	reach: "online" | "away";
	value: unknown;
};

const record = (value: unknown): Row => (value && typeof value === "object" && !Array.isArray(value) ? (value as Row) : {});
const rows = (value: unknown): Row[] => (Array.isArray(value) ? value.filter((row): row is Row => !!row && typeof row === "object") : []);

/** The desktop's last rows, without those of a machine that answers here. */
function lastRows(last: unknown, machines: MachineAnswer[]): Row[] {
	return rows(last)
		.filter((row) => !machines.some((machine) => machine.id === row.machineId))
		.map((row) => ({ ...row, machineReach: "away" }));
}

function machineRows(machines: MachineAnswer[], of: (value: unknown) => unknown): Row[] {
	return machines.flatMap((machine) =>
		rows(of(machine.value)).map((row) => ({
			...row,
			machine: machine.name,
			machineId: machine.id,
			machineReach: machine.reach,
		})),
	);
}

const newest = (key: string) => (left: Row, right: Row) => String(right[key] ?? "").localeCompare(String(left[key] ?? ""));

export function joinAway(route: Exclude<ListRoute, "agents">, path: string, last: unknown, machines: MachineAnswer[]): unknown {
	const online = machines.filter((machine) => machine.reach === "online");
	switch (route) {
		case "attention": {
			const at = (key: string) => (value: unknown) => record(value)[key];
			const joined = (key: string) => [...lastRows(record(last)[key], machines), ...machineRows(machines, at(key))];
			const snapshotId = `away:${JSON.stringify([
				record(last).snapshotId ?? null,
				...machines.map((machine) => [machine.id, machine.reach, record(machine.value).snapshotId ?? null]),
			])}`;
			if (new URLSearchParams(path.split("?")[1] ?? "").get("after") === snapshotId) {
				return { unchanged: true, snapshotId };
			}
			return {
				snapshotId,
				// With nobody there, who waits or runs is not known: the tasks are just the last ones.
				items: online.length > 0 ? joined("items") : [],
				running: online.length > 0 ? joined("running").sort(newest("startedAt")) : [],
				// An open request is answered where it is: only by who is there.
				requests: machineRows(online, at("requests")),
			};
		}
		case "sessions": {
			const limit = Number(new URLSearchParams(path.split("?")[1] ?? "").get("limit")) || undefined;
			return [...lastRows(last, machines), ...machineRows(machines, (value) => value)].sort(newest("updatedAt")).slice(0, limit);
		}
		case "combs":
			return [...lastRows(last, machines), ...machineRows(machines, (value) => value)];
		case "catalog": {
			const own = record(last);
			const others = rows(own.machines)
				.filter((known) => !machines.some((machine) => machine.id === known.id))
				.map((known) => ({ ...known, reach: "away" }));
			return {
				providers: own.providers ?? [],
				repositories: own.repositories ?? [],
				workspaces: own.workspaces ?? [],
				conversations: own.conversations ?? false,
				machines: [
					...others,
					...machines.map((machine) => ({ ...record(machine.value), id: machine.id, name: machine.name, reach: machine.reach })),
				],
			};
		}
		case "agent-requests":
			return { requests: machineRows(online, (value) => record(value).requests) };
		case "task-proposals":
			return { proposals: machineRows(online, (value) => record(value).proposals) };
	}
}

/** "das 18:40", "de ontem, 18:40", "de 24/12, 18:40": when a list was read. */
export function listAge(at: number, now = Date.now()): string {
	const read = new Date(at);
	const two = (value: number) => String(value).padStart(2, "0");
	const time = `${two(read.getHours())}:${two(read.getMinutes())}`;
	const day = (value: number) => new Date(value).setHours(0, 0, 0, 0);
	// Rounded: a day the clocks change is still one.
	const days = Math.round((day(now) - day(at)) / 86_400_000);
	if (days <= 0) return `das ${time}`;
	return days === 1 ? `de ontem, ${time}` : `de ${two(read.getDate())}/${two(read.getMonth() + 1)}, ${time}`;
}

/** What stays on the phone of an answer: names and states, never what was said or asked. */
export function forDisk(value: unknown): unknown {
	if (Array.isArray(value)) return value.map(forDisk);
	if (!value || typeof value !== "object") return value;
	return Object.fromEntries(
		Object.entries(value as Row).map(([key, inner]) => {
			if (key === "snippet") return [key, null];
			if (key === "requests") return [key, []];
			return [key, forDisk(inner)];
		}),
	);
}

/** The team without what it did or said: who is in it, still. */
export function teamFaces(value: unknown): unknown {
	const agents = rows(record(value).agents).map(({ id, name, preset, avatar }) => ({ id, name, preset, avatar }));
	return { agents };
}
