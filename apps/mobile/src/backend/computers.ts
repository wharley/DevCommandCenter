/**
 * One connection to each of the person's computers: the desktop this phone
 * paired with (`home`) and the machines it introduced the phone to
 * (`GET /api/v1/phone/machines`). The screens keep one `Backend`; each task
 * talks to the computer it runs on, directly when that is up and through the
 * desktop otherwise. The path is chosen before anything is sent and an
 * action never goes out twice.
 *
 * Lists come from the desktop while it answers: it already joins its
 * machines, so nothing shows twice (Orca #51647, #67758). Without it they
 * are joined here (`computerLists.ts`), and one computer away never hides
 * another's rows (T3 #55406).
 */
import { fromBase64Url, type DesktopTarget } from "@dcc/remote-protocol";
import { forDisk, joinAway, teamFaces, type MachineAnswer } from "./computerLists";
import { learnOwners, ownPath, targetOf, type ListRoute } from "./computerRoutes";
import { offlineMessage, type RemoteBackend } from "./remote";
import { ApiError, type Backend, type Computers, type ConnectionState, type StreamHandlers } from "./types";

export type MachineAddress = {
	id: string;
	name: string;
	relay: string;
	room: string;
	publicKey: string;
};

/** What the desktop says of itself and its machines (`MACHINES_PATH`). */
export type Known = {
	/** The desktop's name; null from one that does not say it. */
	name: string | null;
	machines: MachineAddress[];
};

export type ComputerStore = {
	loadKnown(): Promise<Known | null>;
	saveKnown(known: Known): Promise<void>;
	loadLists(): Promise<Record<string, unknown>>;
	saveLists(lists: Record<string, unknown>): Promise<void>;
	clear(): Promise<void>;
};

type RequestOptions = { timeoutMs?: number };
type Machine = {
	address: MachineAddress;
	link: RemoteBackend;
	primed: Promise<void>;
	missed: boolean;
	/** Without a connection past the grace; `grace` runs until then. */
	away: boolean;
	grace: ReturnType<typeof setTimeout> | null;
};
type Subscription = { path: () => string; handlers: StreamHandlers; refresh(): void; readAgain(): void; stop(): void };

export const MACHINES_PATH = "/api/v1/phone/machines";
const LIFECYCLE = "/api/v1/events/stream?kinds=lifecycle";
/** Without a connection for this long a computer is away; a blip shows nothing. */
const AWAY_GRACE_MS = 2_500;
/** A desktop asleep keeps its socket for a while: past this, it is asked if it is there. */
const HOME_SLOW_MS = 5_000;
const WAIT_ONLINE_MS = 12_000;
const MACHINE_READ_MS = 8_000;
/** The catalog asks each agent on the computer for its models. */
const CATALOG_READ_MS = 25_000;
const SAVE_AFTER_MS = 1_000;
/** Without any computer for this long, or once each refused a call, nobody answers. */
const NOBODY_MS = 5_000;
/** When the lists were last read, among them; written again at most this often. */
const READ_AT = "readAt";
const READ_AT_EVERY_MS = 60_000;

export function machineTarget(address: MachineAddress): DesktopTarget {
	return { relay: address.relay, room: address.room, desktopPublicKey: fromBase64Url(address.publicKey) };
}

export class ComputersBackend implements Backend {
	readonly mode = "remote" as const;
	private readonly machines = new Map<string, Machine>();
	private readonly owners = new Map<string, string | null>();
	/** Each computer's last lists, by `<computer>:<route>` (`home` or a machine's id). */
	private lists: Record<string, unknown> = {};
	private readonly listeners = new Set<(state: ConnectionState) => void>();
	private readonly arrivals = new Set<() => void>();
	private readonly subscriptions = new Set<Subscription>();
	private readonly ready: Promise<void>;
	private homeWas: ConnectionState["kind"];
	private homeName: string | null = null;
	/** Nobody waits for the desktop: a dial failed, or it is gone past the grace. */
	private homeAway = false;
	private grace: ReturnType<typeof setTimeout> | null = null;
	/** What the phone kept is here, its machines among it. */
	private restored = false;
	private homeMissed = false;
	/** Said until somebody answers: a retry does not take it back. */
	private nobody = false;
	private nobodyWait: ReturnType<typeof setTimeout> | null = null;
	private savedReadAt = 0;
	private saving: ReturnType<typeof setTimeout> | null = null;
	private asking = false;
	/** The machines changed while the desktop was being asked. */
	private askAgain = false;
	/** What the phone's copy of the lists says now. */
	private saved = "";
	private disposed = false;

	constructor(
		private readonly home: RemoteBackend,
		private readonly connect: (address: MachineAddress) => RemoteBackend,
		private readonly store: ComputerStore,
	) {
		this.homeWas = home.state().kind;
		if (this.homeWas !== "online") this.waitForHome();
		this.ready = this.restore();
		home.onState((state) => this.homeChanged(state));
		home.subscribe(() => LIFECYCLE, {
			onEvent: (event) => {
				if (event.event === "machine-lists") void this.askMachines();
			},
		});
		if (this.homeWas === "online") void this.askMachines();
		this.watchNobody();
	}

	state(): ConnectionState {
		const home = this.home.state();
		if (home.kind === "online" || home.kind === "unpaired") return home;
		return this.anyMachineOnline() ? { kind: "online" } : home;
	}

	computers(): Computers {
		const machines = [...this.machines.values()].map(({ address, link, away }) => ({
			id: address.id,
			name: address.name,
			state: link.state(),
			away,
		}));
		return {
			home: { name: this.homeName ?? "Computador", state: this.home.state() },
			machines,
			homeAway: this.homeAway && (this.nobody || this.anyMachineOnline()),
			nobody: this.nobody ? { listsAt: this.readAt() } : null,
		};
	}

	onState(listener: (state: ConnectionState) => void): () => void {
		this.listeners.add(listener);
		return () => this.listeners.delete(listener);
	}

	/** Each computer that answers now, for what every one is told (push, presence). */
	online(): RemoteBackend[] {
		return this.links().filter((link) => link.state().kind === "online");
	}

	onArrival(listener: () => void): () => void {
		this.arrivals.add(listener);
		return () => this.arrivals.delete(listener);
	}

	reconnectNow(): void {
		for (const link of this.links()) link.reconnectNow();
	}

	async foreground(): Promise<void> {
		// Opened again: a call of now says who is there, not the last one.
		if (this.nobody) {
			this.forgetMisses();
			this.changed();
		}
		await Promise.all(this.links().map((link) => link.foreground()));
	}

	dispose(): void {
		if (this.disposed) return;
		this.disposed = true;
		if (this.grace) clearTimeout(this.grace);
		this.stopNobodyWait();
		if (this.saving) {
			clearTimeout(this.saving);
			this.saving = null;
		}
		for (const subscription of [...this.subscriptions]) subscription.stop();
		for (const machine of this.machines.values()) this.stopGrace(machine);
		for (const link of this.links()) link.dispose();
		this.machines.clear();
		this.listeners.clear();
		this.arrivals.clear();
	}

	/** The person forgot the desktop here: it revokes this phone, there and on its machines. */
	async leave(): Promise<void> {
		if (this.home.state().kind === "online") {
			await this.home.request("POST", "/api/v1/phone/leave").catch(() => {});
		}
	}

	async request<T>(method: string, path: string, body?: unknown, options?: RequestOptions): Promise<T> {
		await this.ready;
		const target = targetOf(method, path);
		if (target.kind === "team") return (await this.requestTeam(target.id, method, target.path, body, options)) as T;
		if (target.kind === "lists") return (await this.requestLists(target.route, path, options)) as T;
		if (this.machines.size > 0) {
			switch (target.kind) {
				case "machine": {
					const direct = this.machines.get(target.id);
					const link = await this.pick(direct);
					const answer = await link.request<T>(method, link === this.home ? path : target.path, body, options);
					learnOwners(this.owners, answer, target.id);
					return answer;
				}
				case "owner":
					return (await this.pick(await this.ownerOf(target.id))).request<T>(method, path, body, options);
				case "any": {
					const machine = this.home.state().kind === "online" ? undefined : this.onlineMachines()[0];
					return (machine?.link ?? this.home).request<T>(method, path, body, options);
				}
				case "home":
					break;
			}
		}
		return this.home.request<T>(method, path, body, options);
	}

	subscribe(path: () => string, handlers: StreamHandlers): () => void {
		const target = targetOf("GET", path());
		const subscription =
			target.kind === "owner" ? this.followTask(target.id, path, handlers) : this.followAll(path, handlers);
		this.subscriptions.add(subscription);
		subscription.refresh();
		return () => subscription.stop();
	}

	// ---------- streams ----------

	/** One task's stream, on the best path to it; it moves when that changes, from the cursor on. */
	private followTask(id: string, path: () => string, handlers: StreamHandlers): Subscription {
		let on: RemoteBackend | null = null;
		let cancel: (() => void) | null = null;
		let opened = false;
		const subscription: Subscription = {
			path,
			handlers,
			refresh: () => {
				const machine = this.machines.get(this.owners.get(id) ?? "")?.link;
				const online = [machine, this.home].find((link) => link?.state().kind === "online");
				// Nobody is up: stay, the link reopens it by itself.
				const next = online ?? on ?? this.home;
				if (next === on) return;
				cancel?.();
				on = next;
				cancel = next.subscribe(path, {
					onEvent: handlers.onEvent,
					onOpen: () => {
						const again = opened;
						opened = true;
						handlers.onOpen?.(again);
					},
				});
			},
			// The task's own stream moves by itself.
			readAgain: () => {},
			stop: () => {
				cancel?.();
				cancel = null;
				this.subscriptions.delete(subscription);
			},
		};
		return subscription;
	}

	/**
	 * What happens on every computer. The desktop's opening says when to read
	 * again; a machine's only while the desktop is away, when the lists are its.
	 */
	private followAll(path: () => string, handlers: StreamHandlers): Subscription {
		const streams = new Map<RemoteBackend, () => void>();
		let opened = false;
		const open = (reopened: boolean) => {
			const again = opened || reopened;
			opened = true;
			handlers.onOpen?.(again);
		};
		const subscription: Subscription = {
			path,
			handlers,
			refresh: () => {
				const links = this.links();
				for (const [link, cancel] of streams) {
					if (links.includes(link)) continue;
					cancel();
					streams.delete(link);
				}
				for (const link of links) {
					if (streams.has(link)) continue;
					const cancel = link.subscribe(path, {
						onEvent: handlers.onEvent,
						onOpen: (reopened) => {
							if (link === this.home || this.home.state().kind !== "online") open(reopened);
						},
					});
					streams.set(link, cancel);
				}
			},
			readAgain: () => {
				if (this.nobody || this.anyMachineOnline()) open(true);
			},
			stop: () => {
				for (const cancel of streams.values()) cancel();
				streams.clear();
				this.subscriptions.delete(subscription);
			},
		};
		return subscription;
	}

	// ---------- paths ----------

	private links(): RemoteBackend[] {
		return [this.home, ...[...this.machines.values()].map((machine) => machine.link)];
	}

	private onlineMachines(): Machine[] {
		return [...this.machines.values()].filter((machine) => machine.link.state().kind === "online");
	}

	private anyMachineOnline(): boolean {
		return this.onlineMachines().length > 0;
	}

	/** The machine a task is on; undefined for the desktop's, or one only it reaches. */
	private async ownerOf(id: string): Promise<Machine | undefined> {
		if (!this.owners.has(id) && this.home.state().kind !== "online") {
			// Opened from a notification with the desktop off: the machines say.
			await this.until(() => this.home.state().kind === "online" || this.anyMachineOnline(), WAIT_ONLINE_MS);
			await Promise.all(this.onlineMachines().map((machine) => machine.primed));
		}
		const owner = this.owners.get(id);
		return owner ? this.machines.get(owner) : undefined;
	}

	private async pick(machine: Machine | undefined): Promise<RemoteBackend> {
		if (!machine) return this.home;
		const up = () => [machine.link, this.home].find((link) => link.state().kind === "online");
		await this.until(() => !!up() || this.home.state().kind === "unpaired", WAIT_ONLINE_MS);
		const link = up();
		if (link) return link;
		throw new Error(offlineMessage(this.home.state()));
	}

	/** Resolves once `check` holds or the time is over. */
	private until(check: () => boolean, timeoutMs: number): Promise<void> {
		if (check() || this.disposed) return Promise.resolve();
		return new Promise((resolve) => {
			const done = () => {
				clearTimeout(timer);
				stop();
				resolve();
			};
			const timer = setTimeout(done, timeoutMs);
			const stop = this.onState(() => {
				if (check()) done();
			});
		});
	}

	// ---------- teams ----------

	/**
	 * A machine's own team and conversation, from it alone: through the
	 * desktop, one that does not know the name would answer with its own.
	 */
	private async requestTeam(id: string, method: string, path: string, body?: unknown, options?: RequestOptions): Promise<unknown> {
		const machine = this.machines.get(id);
		if (!machine) throw new Error("Essa máquina não está mais ligada a este celular.");
		const online = () => machine.link.state().kind === "online";
		const faces = method === "GET" && path.split("?")[0] === "/api/v1/mobile/agents";
		await this.until(() => online() || machine.away || this.machines.get(id) !== machine, WAIT_ONLINE_MS);
		if (online()) {
			try {
				const answer = await machine.link.request(method, path, body, options);
				if (faces) this.keep(id, "agents", path, answer);
				else learnOwners(this.owners, answer, id);
				return answer;
			} catch (error) {
				// Gone while answering: who was in the team is still known.
				if (!faces || online()) throw error;
			}
		}
		const kept = faces ? this.lists[`${id}:agents`] : undefined;
		if (kept === undefined) throw new Error(offlineMessage(machine.link.state()));
		return kept;
	}

	// ---------- lists ----------

	private async requestLists(route: ListRoute, path: string, options?: RequestOptions): Promise<unknown> {
		const over = () => ["online", "unpaired"].includes(this.home.state().kind);
		// A second time when it dropped while answering and came right back.
		for (let turn = 0; turn < 2; turn += 1) {
			await this.until(() => over() || this.homeAway, WAIT_ONLINE_MS);
			if (!over()) break;
			// Asleep, it neither answers nor hangs up: find out, and go on without it.
			const slow = setTimeout(() => {
				if (this.anyMachineOnline()) void this.home.foreground();
			}, HOME_SLOW_MS);
			try {
				return await this.listsFromHome(route, path, options);
			} catch (error) {
				if (error instanceof ApiError || over() || !this.anyMachineOnline()) throw error;
			} finally {
				clearTimeout(slow);
			}
		}
		await this.until(() => over() || this.nobody || this.anyMachineOnline(), WAIT_ONLINE_MS);
		return over() ? this.listsFromHome(route, path, options) : this.listsWithoutHome(route, path);
	}

	private async listsFromHome(route: ListRoute, path: string, options?: RequestOptions): Promise<unknown> {
		const answer = await this.home.request("GET", path, undefined, options);
		this.keep("home", route, path, answer);
		return route === "task-proposals" ? this.withProposals(path, answer) : answer;
	}

	/** The desktop lists its own proposals only. */
	private async withProposals(path: string, answer: unknown): Promise<unknown> {
		const machines = await this.readMachines("task-proposals", path);
		const own = (answer as { proposals?: unknown[] } | null)?.proposals ?? [];
		const theirs = joinAway("task-proposals", path, null, machines) as { proposals: unknown[] };
		return { proposals: [...own, ...theirs.proposals] };
	}

	private async listsWithoutHome(route: ListRoute, path: string): Promise<unknown> {
		if (route === "agents") {
			// This route is the desktop's own team: its last faces.
			const team = this.lists["home:agents"];
			if (team === undefined || !(this.nobody || this.anyMachineOnline())) throw new Error(offlineMessage(this.home.state()));
			return team;
		}
		const machines = await this.readMachines(route, path);
		if (!machines.some((machine) => machine.reach === "online")) {
			const kept = this.lists[`home:${route}`] !== undefined || machines.length > 0;
			if (!this.nobody || !kept) throw new Error(offlineMessage(this.home.state()));
		}
		return joinAway(route, path, this.lists[`home:${route}`], machines);
	}

	/** Each machine's own rows: what it answers now, else its last ones. */
	private async readMachines(route: Exclude<ListRoute, "agents">, path: string): Promise<MachineAnswer[]> {
		// Asked in full: what the phone holds is every computer's together.
		const asked = ownPath(route === "attention" ? path.split("?")[0]! : path);
		const timeoutMs = route === "catalog" ? CATALOG_READ_MS : MACHINE_READ_MS;
		const answers = await Promise.all(
			[...this.machines.values()].map(async ({ address, link }): Promise<MachineAnswer | null> => {
				const { id, name } = address;
				if (link.state().kind === "online") {
					try {
						const value = await link.request("GET", asked, undefined, { timeoutMs });
						this.keep(id, route, asked, value);
						return { id, name, reach: "online", value };
					} catch {
						// Its last answer stands.
					}
				}
				const value = this.lists[`${id}:${route}`];
				return value === undefined ? null : { id, name, reach: "away", value };
			}),
		);
		return answers.filter((answer) => answer !== null);
	}

	private keep(computer: string, route: ListRoute, path: string, value: unknown) {
		const source = computer === "home" ? null : computer;
		learnOwners(this.owners, value, source);
		if (route === "combs" && Array.isArray(value)) {
			for (const comb of value as Array<{ id?: unknown; machineId?: unknown }>) {
				if (typeof comb.id === "string") this.owners.set(comb.id, typeof comb.machineId === "string" ? comb.machineId : source);
			}
		}
		if (route === "task-proposals") {
			for (const proposal of (value as { proposals?: Array<{ id?: unknown }> } | null)?.proposals ?? []) {
				if (typeof proposal.id === "string") this.owners.set(proposal.id, source);
			}
		}
		this.refreshStreams();
		if (route === "attention" || route === "sessions") {
			this.lists[READ_AT] = Date.now();
			if (Date.now() - this.savedReadAt >= READ_AT_EVERY_MS) this.save();
		}
		// "Nothing changed" says nothing; open requests and proposals do not outlive their moment.
		if ((value as { unchanged?: unknown } | null)?.unchanged === true) return;
		if (route === "agent-requests" || route === "task-proposals") return;
		// A search for words is not the latest conversations.
		if (new URLSearchParams(path.split("?")[1] ?? "").has("q")) return;
		this.lists[`${computer}:${route}`] = route === "agents" ? teamFaces(value) : value;
		this.save();
	}

	private readAt(): number | null {
		const at = this.lists[READ_AT];
		return typeof at === "number" ? at : null;
	}

	private save() {
		if (this.saving || this.disposed) return;
		this.saving = setTimeout(() => {
			this.saving = null;
			const lists = forDisk(this.lists) as Record<string, unknown>;
			const text = JSON.stringify({ ...lists, [READ_AT]: null });
			const readAt = this.readAt() ?? 0;
			if (text === this.saved && readAt - this.savedReadAt < READ_AT_EVERY_MS) return;
			this.saved = text;
			this.savedReadAt = readAt;
			void this.store.saveLists(lists).catch(() => {});
		}, SAVE_AFTER_MS);
	}

	// ---------- machines ----------

	private async restore(): Promise<void> {
		const [known, lists] = await Promise.all([
			this.store.loadKnown().catch(() => null),
			this.store.loadLists().catch(() => ({})),
		]);
		if (this.disposed) return;
		this.restored = true;
		this.lists = { ...lists, ...this.lists };
		for (const [key, value] of Object.entries(lists)) {
			if (key === READ_AT) continue;
			const computer = key.slice(0, key.lastIndexOf(":"));
			learnOwners(this.owners, value, computer === "home" ? null : computer);
		}
		this.homeName ??= known?.name ?? null;
		this.setMachines(known?.machines ?? []);
	}

	private homeChanged(state: ConnectionState) {
		const was = this.homeWas;
		this.homeWas = state.kind;
		if (was === "connecting" && state.kind === "offline") this.homeMissed = true;
		if (state.kind === "online" || state.kind === "unpaired") {
			if (this.grace) clearTimeout(this.grace);
			this.grace = null;
			this.homeAway = false;
		} else if (was === "online") {
			this.waitForHome();
		} else if (state.kind === "offline") {
			this.lostHome();
		}
		const arrived = state.kind === "online" && was !== "online";
		if (arrived) void this.askMachines();
		if (state.kind === "unpaired") this.forgetMachines();
		this.changed();
		if (arrived) this.arrived();
	}

	private waitForHome() {
		if (this.grace) clearTimeout(this.grace);
		this.grace = setTimeout(() => this.lostHome(), AWAY_GRACE_MS);
	}

	private lostHome() {
		if (this.homeAway || this.disposed) return;
		if (this.grace) clearTimeout(this.grace);
		this.grace = null;
		this.homeAway = true;
		this.changed();
		this.computerLost();
	}

	/** Marks when nobody answers, and takes it back when somebody does. */
	private watchNobody() {
		if (["online", "unpaired"].includes(this.home.state().kind) || this.anyMachineOnline()) {
			this.forgetMisses();
			return;
		}
		if (this.nobody) return;
		if (this.restored && this.homeMissed && [...this.machines.values()].every((machine) => machine.missed)) {
			this.markNobody();
			return;
		}
		this.nobodyWait ??= setTimeout(() => this.markNobody(), NOBODY_MS);
	}

	private markNobody() {
		this.stopNobodyWait();
		if (this.nobody || this.disposed) return;
		this.nobody = true;
		this.homeAway = true;
		this.changed();
		this.computerLost();
	}

	private forgetMisses() {
		this.stopNobodyWait();
		this.nobody = false;
		this.homeMissed = false;
		for (const machine of this.machines.values()) machine.missed = false;
	}

	private stopNobodyWait() {
		if (this.nobodyWait) clearTimeout(this.nobodyWait);
		this.nobodyWait = null;
	}

	/** The desktop revoked this phone: so did the machines it introduced it to. */
	private forgetMachines() {
		this.setMachines([]);
		this.lists = {};
		this.saved = "";
		if (this.saving) {
			clearTimeout(this.saving);
			this.saving = null;
		}
		void this.store.clear().catch(() => {});
	}

	/** Which machines the desktop introduced this phone to, now. */
	private async askMachines(): Promise<void> {
		if (this.asking) {
			this.askAgain = true;
			return;
		}
		this.asking = true;
		try {
			await this.ready;
			const answer = await this.home.request<Partial<Known>>("GET", MACHINES_PATH);
			const machines = answer?.machines;
			if (this.disposed || !Array.isArray(machines)) return;
			this.homeName = answer.name || null;
			this.setMachines(machines);
			await this.store.saveKnown({ name: this.homeName, machines });
		} catch (error) {
			// A desktop from before this: everything goes through it.
			if (error instanceof ApiError && error.status === 404 && !this.disposed) {
				this.setMachines([]);
				await this.store.saveKnown({ name: null, machines: [] }).catch(() => {});
			}
		} finally {
			this.asking = false;
			if (this.askAgain && !this.disposed) {
				this.askAgain = false;
				void this.askMachines();
			}
		}
	}

	private setMachines(addresses: MachineAddress[]) {
		if (this.disposed) return;
		for (const [id, machine] of [...this.machines]) {
			const next = addresses.find((address) => address.id === id);
			const same =
				next?.relay === machine.address.relay &&
				next.room === machine.address.room &&
				next.publicKey === machine.address.publicKey;
			// Refused and still listed: introduced again, so it is tried again.
			if (same && machine.link.state().kind !== "unpaired") {
				machine.address = next;
				continue;
			}
			this.stopGrace(machine);
			machine.link.dispose();
			this.machines.delete(id);
			if (!next) delete this.lists[`${id}:agents`];
		}
		for (const address of addresses) {
			if (this.machines.has(address.id)) continue;
			let link: RemoteBackend;
			try {
				link = this.connect(address);
			} catch {
				continue; // an address this version cannot read
			}
			const machine: Machine = { address, link, primed: Promise.resolve(), missed: false, away: false, grace: null };
			this.machines.set(address.id, machine);
			this.watchMachine(machine);
			const prime = () => {
				machine.primed = link
					.request("GET", ownPath("/api/v1/sessions/search?limit=120"), undefined, { timeoutMs: MACHINE_READ_MS })
					.then((rows) => {
						learnOwners(this.owners, rows, address.id);
						this.refreshStreams();
					})
					.catch(() => {});
			};
			let was = link.state().kind;
			if (was === "online") prime();
			link.onState((state) => {
				const lost = was === "online" && state.kind !== "online";
				const arrived = state.kind === "online" && was !== "online";
				if (arrived) prime();
				if (was === "connecting" && state.kind === "offline") machine.missed = true;
				was = state.kind;
				this.watchMachine(machine);
				this.changed();
				if (arrived) this.arrived();
				// While the desktop is on, it says so itself.
				if (lost && this.homeAway) this.computerLost();
			});
		}
		this.changed();
	}

	/** Away once the grace is over; back as soon as it answers. */
	private watchMachine(machine: Machine) {
		const { kind } = machine.link.state();
		if (kind === "online") {
			this.stopGrace(machine);
			machine.away = false;
		} else if (!machine.away) {
			machine.grace ??= setTimeout(() => {
				machine.grace = null;
				machine.away = true;
				this.changed();
			}, AWAY_GRACE_MS);
		}
	}

	private stopGrace(machine: Machine) {
		if (machine.grace) clearTimeout(machine.grace);
		machine.grace = null;
	}

	private arrived() {
		for (const listener of [...this.arrivals]) listener();
	}

	/** The lists change with who answers: the screens read them again. */
	private computerLost() {
		for (const subscription of [...this.subscriptions]) subscription.readAgain();
	}

	private refreshStreams() {
		for (const subscription of [...this.subscriptions]) subscription.refresh();
	}

	private changed() {
		if (this.disposed) return;
		this.watchNobody();
		this.refreshStreams();
		const state = this.state();
		for (const listener of [...this.listeners]) listener(state);
	}
}
