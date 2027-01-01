/**
 * The task being written on the home: the text, where it goes (computer,
 * project, worktree), who does it (agent, model, access) and its files. It
 * outlives the composer — closed without sending, it is still there.
 *
 * With a paired machine, the projects, agents, files and creation are that
 * machine's (`?machineId=`), as Orca's phone picks the computer first.
 */
import {
	accessPolicies,
	catalogOn,
	conversationUnavailableReason,
	defaultModelId,
	defaultProviderId,
	noProjectLabel,
	pickAccessPolicy,
	providerUnavailableReason,
	repositoryLabel,
	taskRequestBody,
	type AccessPolicy,
	type MobileCatalog,
} from "@dcc/mobile-core";
import * as Crypto from "expo-crypto";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { loadProjectAccess, saveProjectAccess } from "../../backend/accessStore";
import { loadDraft, saveDraft } from "../../backend/draftStore";
import { useBackend, useComputers } from "../../backend/session";
import { useDictation } from "../../dictation/useDictation";
import { useAttachments } from "../../ui/ComposerTools";
import { isAway } from "../../ui/MachineAway";
import { useHomeData } from "../homeData";
import { useNewTask } from "./NewTaskProvider";

/** The last agent picked on this phone, so the next task starts from it. */
let rememberedPick: { providerId: string; model: string | null } | null = null;

const SAVE_MS = 400;
/** The conversations share one access choice: each has a project id of its own. */
const CONVERSATIONS_ACCESS = "dcc-conversations";

export function useNewTaskDraft(
	/** The project the home shows, if it shows one: an empty composer opens on it. */
	scopeRepositoryId: string | null,
	/** The home shows the conversations: an empty composer opens without a project. */
	scopeConversations = false,
) {
	const backend = useBackend();
	const computers = useComputers();
	const desktopAway = computers?.homeAway ?? false;
	const { catalog, loadCatalog } = useHomeData();
	const { open, wanted, create, close } = useNewTask();

	const [prompt, setPrompt] = useState("");
	const [machineId, setMachineId] = useState<string | null>(null);
	const [repositoryId, setRepositoryId] = useState<string | null>(null);
	/** "Sem projeto" was picked; whether this computer can is another matter. */
	const [withoutProject, setWithoutProject] = useState(false);
	const [providerId, setProviderId] = useState<string | null>(null);
	const [model, setModel] = useState<string | null>(null);
	const [worktree, setWorktree] = useState(true);
	const [planMode, setPlanMode] = useState(false);
	const [access, setAccess] = useState<AccessPolicy | null>(null);
	/** What the person chose; null: the desktop's default. */
	const [autoResumePick, setAutoResume] = useState<boolean | null>(null);
	const [autoResumeDefault, setAutoResumeDefault] = useState<boolean | null>(null);
	const autoResume = autoResumePick ?? autoResumeDefault;

	// The files go to the computer the task is made on.
	const attachments = useAttachments(backend, machineId);
	const dictation = useDictation(prompt, setPrompt);
	const empty = !prompt.trim() && attachments.items.length === 0;

	// ---- the text outlives the app ----
	const restored = useRef(false);
	useEffect(() => {
		void loadDraft().then((text) => {
			restored.current = true;
			setPrompt((now) => now || text);
		});
	}, []);
	useEffect(() => {
		if (!restored.current) return;
		const timer = setTimeout(() => saveDraft(prompt), SAVE_MS);
		return () => clearTimeout(timer);
	}, [prompt]);

	// ---- where it goes ----
	/** The project, agent and model a computer starts with. */
	const startOn = useCallback((place: MobileCatalog, repository?: string | null) => {
		setRepositoryId(pickRepository(place, repository));
		const id = defaultProviderId(place.providers, rememberedPick?.providerId);
		const picked = place.providers.find((p) => p.id === id);
		const remembered = rememberedPick?.providerId === id ? rememberedPick.model : null;
		setProviderId(id);
		setModel(remembered && picked?.models.some((m) => m.id === remembered) ? remembered : defaultModelId(picked));
	}, []);

	/** The opening already settled: a catalog read behind it changes no choice. */
	const settled = useRef(false);
	useEffect(() => {
		if (!open) {
			settled.current = false;
			return;
		}
		if (!catalog || settled.current) return;
		settled.current = true;
		const here = catalogOn(catalog, machineId);
		// A draft keeps its project, unless another was asked for by name.
		const target = wanted ?? (empty ? scopeRepositoryId : null);
		if (target) setWithoutProject(false);
		else if (empty && scopeConversations) setWithoutProject(true);
		if (target && !here.repositories.some((r) => r.id === target) && catalog.repositories.some((r) => r.id === target)) {
			setMachineId(null);
			startOn(catalog, target);
			return;
		}
		if (target && here.repositories.some((r) => r.id === target)) {
			if (providerId) setRepositoryId(target);
			else startOn(here, target);
			return;
		}
		if (repositoryId && here.repositories.some((r) => r.id === repositoryId)) return;
		// Without the desktop, the task starts on a machine that answers.
		const up = desktopAway ? catalog.machines?.find((m) => m.reach === "online") : undefined;
		setMachineId(up?.id ?? null);
		startOn(catalogOn(catalog, up?.id));
	}, [open, catalog, wanted, empty, scopeRepositoryId, scopeConversations, machineId, repositoryId, providerId, desktopAway, startOn]);

	const [loadError, setLoadError] = useState<string | null>(null);
	const reload = useCallback(() => {
		setLoadError(null);
		void loadCatalog().then(setLoadError);
	}, [loadCatalog]);
	// Projects and agents may have changed on the computer since the last read.
	useEffect(() => {
		if (open) reload();
	}, [open, reload]);

	useEffect(() => {
		let cancelled = false;
		backend
			.request<{ autoResume?: boolean }>("GET", "/api/v1/usage-limit/settings")
			.then((settings) => {
				if (!cancelled) setAutoResumeDefault(settings.autoResume === true);
			})
			.catch(() => {});
		return () => {
			cancelled = true;
		};
	}, [backend, open]);

	const place = useMemo(() => (catalog ? catalogOn(catalog, machineId) : null), [catalog, machineId]);
	const machines = catalog?.machines ?? [];
	const machine = machines.find((m) => m.id === machineId) ?? null;
	const desktopName = desktopAway && computers ? computers.home.name : "Este Mac";
	const provider = place?.providers.find((p) => p.id === providerId) ?? null;
	/** Why this computer starts none, or null when it does. */
	const conversationRefused = conversationUnavailableReason(place, machineId !== null);
	// With no project there, talking without one is what is left to do.
	const conversation = !!place && conversationRefused === null && (withoutProject || place.repositories.length === 0);
	const repository = conversation ? null : (place?.repositories.find((r) => r.id === repositoryId) ?? null);
	/** The chosen computer does not answer: the draft stays, nothing goes. */
	const placeAway = machineId ? isAway(machine?.reach) : desktopAway;

	const chooseComputer = (id: string | null) => {
		if (id === machineId || !catalog) return;
		setMachineId(id);
		startOn(catalogOn(catalog, id));
	};

	// ---- access: the level last picked for this project on this phone, if this agent offers it ----
	const projectKey = conversation ? CONVERSATIONS_ACCESS : (repository?.projectId ?? null);
	const availableAccess = useMemo(() => accessPolicies(provider), [provider]);
	useEffect(() => {
		let cancelled = false;
		if (!projectKey) {
			setAccess(pickAccessPolicy(availableAccess));
			return;
		}
		void loadProjectAccess(projectKey).then((remembered) => {
			if (!cancelled) setAccess(pickAccessPolicy(availableAccess, remembered));
		});
		return () => {
			cancelled = true;
		};
	}, [projectKey, availableAccess]);
	const chooseAccess = (policy: AccessPolicy) => {
		setAccess(policy);
		if (projectKey) saveProjectAccess(projectKey, policy);
	};

	const uploading = attachments.items.some((item) => item.status === "uploading");
	const ready =
		!placeAway &&
		(conversation || !!repository) &&
		(!!prompt.trim() || attachments.items.some((item) => item.status === "ready")) &&
		!uploading &&
		!!provider &&
		providerUnavailableReason(provider) === null;

	const send = () => {
		if (!ready || !provider) return;
		// Creating ends the dictation with what was heard: a late word must not
		// land in the emptied field.
		dictation.cancel();
		rememberedPick = { providerId: provider.id, model };
		create(
			{
				machineId,
				body: taskRequestBody({
					requestId: Crypto.randomUUID(),
					repositoryId: repository?.id ?? null,
					prompt: attachments.queue.prompt(prompt),
					providerId: provider.id,
					model,
					worktree,
					access,
					autoResume,
					planMode,
				}),
			},
			repository ? repositoryLabel(repository) : noProjectLabel(),
		);
		setPrompt("");
		saveDraft("");
		attachments.queue.clear();
		// The next task starts from the safe defaults again.
		setWorktree(true);
		setPlanMode(false);
		setAutoResume(null);
		close();
	};

	return {
		open,
		close: () => {
			dictation.stop();
			close();
		},
		catalog,
		loadError,
		reload,
		prompt,
		setPrompt,
		empty,
		attachments,
		dictation,
		place,
		machines,
		machineId,
		computerName: machine?.name ?? desktopName,
		desktopName,
		desktopAway,
		placeAway,
		chooseComputer,
		repository,
		setRepositoryId: (id: string) => {
			setWithoutProject(false);
			setRepositoryId(id);
		},
		conversation,
		conversationRefused,
		startConversation: () => setWithoutProject(true),
		provider,
		model,
		setAgent: (nextProvider: string, nextModel: string | null) => {
			setProviderId(nextProvider);
			setModel(nextModel);
		},
		worktree,
		setWorktree,
		planMode,
		setPlanMode,
		autoResume,
		setAutoResume,
		access,
		availableAccess,
		chooseAccess,
		ready,
		send,
	};
}

export type NewTaskDraft = ReturnType<typeof useNewTaskDraft>;

/** The project of the most recently touched workspace, unless one was asked for. */
function pickRepository(catalog: MobileCatalog, wanted?: string | null): string | null {
	if (wanted && catalog.repositories.some((r) => r.id === wanted)) return wanted;
	const recent = [...catalog.workspaces]
		.filter((w) => w.state !== "archived")
		.sort((a, b) => (b.updatedAt ?? "").localeCompare(a.updatedAt ?? ""))[0];
	const byRecent = recent && catalog.repositories.find((r) => r.rootPath === recent.rootPath);
	return (byRecent ?? catalog.repositories[0])?.id ?? null;
}
