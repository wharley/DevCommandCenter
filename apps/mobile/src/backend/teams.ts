/**
 * Each computer's team, read from that computer (`/api/v1/mobile/agents`):
 * always sending back the `snapshotId` held, so an unchanged answer is a few
 * bytes over the relay. A computer that does not answer keeps its last team;
 * one that left takes its team with it, a late answer included.
 */
import { onMachine, parseResidentAgents, type ResidentAgent } from "@dcc/mobile-core";
import { ApiError, type Backend } from "./types";

/**
 * `loading` until the first answer; `offline` while it does not answer,
 * `old` when its DCC has no team to show, `failed` when it answers an error.
 */
export type TeamStatus = "loading" | "ready" | "offline" | "old" | "failed";
export type Team = {
	agents: ResidentAgent[];
	status: TeamStatus;
	/** When the computer itself last answered; 0: what is here was kept. */
	answeredAt: number;
};

type Entry = { team: Team; snapshot: string | null; reading: boolean; again: boolean };

export const NO_TEAM: Team = { agents: [], status: "loading", answeredAt: 0 };

export class Teams {
	private readonly entries = new Map<string | null, Entry>();
	private disposed = false;

	constructor(
		private readonly backend: Pick<Backend, "request">,
		private readonly changed: () => void,
		private readonly now: () => number = Date.now,
	) {}

	team(computer: string | null): Team {
		return this.entries.get(computer)?.team ?? NO_TEAM;
	}

	/** The computers there are now: a new one is read, one that left is forgotten. */
	keep(computers: Array<string | null>): void {
		let left = false;
		for (const id of [...this.entries.keys()]) {
			if (computers.includes(id)) continue;
			this.entries.delete(id);
			left = true;
		}
		for (const id of computers) if (!this.entries.has(id)) this.read(id);
		if (left) this.changed();
	}

	readAll(): void {
		for (const id of [...this.entries.keys()]) this.read(id);
	}

	read(computer: string | null): void {
		if (this.disposed) return;
		let entry = this.entries.get(computer);
		if (!entry) {
			entry = { team: NO_TEAM, snapshot: null, reading: false, again: false };
			this.entries.set(computer, entry);
		}
		if (entry.reading) {
			entry.again = true;
			return;
		}
		void this.ask(computer, entry);
	}

	dispose(): void {
		this.disposed = true;
		this.entries.clear();
	}

	private async ask(computer: string | null, entry: Entry): Promise<void> {
		entry.reading = true;
		const after = entry.snapshot;
		const path = `/api/v1/mobile/agents${after ? `?after=${encodeURIComponent(after)}` : ""}`;
		let next = entry.team;
		try {
			const read = parseResidentAgents(await this.backend.request("GET", onMachine(path, computer)), after);
			entry.snapshot = read?.snapshotId ?? null;
			if (read) {
				next = {
					agents: read.unchanged ? next.agents : read.agents,
					status: "ready",
					// The faces kept of a computer away carry no snapshot.
					answeredAt: read.snapshotId ? this.now() : next.answeredAt,
				};
			}
		} catch (error) {
			const status = !(error instanceof ApiError) ? "offline" : error.status === 404 ? "old" : "failed";
			next = { ...next, status };
		}
		entry.reading = false;
		// It left while being asked.
		if (this.disposed || this.entries.get(computer) !== entry) return;
		entry.team = next;
		this.changed();
		if (entry.again) {
			entry.again = false;
			this.read(computer);
		}
	}
}
