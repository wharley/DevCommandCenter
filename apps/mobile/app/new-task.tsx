/**
 * Nova tarefa: the project's mascot asks what to do; quiet rows name the
 * project, where it runs and the access level, each opening its sheet; the
 * composer sits at the bottom with `+` (attach, planejar antes, retomar após
 * o limite), the agent and model pill, dictation and send. Creation runs on the desktop
 * (`POST /api/v1/mobile/tasks`, idempotent by `requestId`); the phone polls
 * its progress and opens the thread as soon as the session exists.
 *
 * With a paired machine, a "Computador" row comes first: on a machine the
 * projects, agents, files and creation are that machine's (`?machineId=`,
 * which the computer hands to it), as Orca's phone picks the computer first.
 */
import {
	accessLabel,
	accessPolicies,
	applyFileMention,
	catalogOn,
	defaultModelId,
	defaultProviderId,
	findActiveFileMention,
	onMachine,
	pickAccessPolicy,
	providerUnavailableReason,
	repositoryLabel,
	t,
	taskRequestBody,
	type AccessPolicy,
	type CatalogMachine,
	type MobileCatalog,
	type TaskProgress,
} from "@dcc/mobile-core";
import { loadProjectAccess, saveProjectAccess } from "@/backend/accessStore";
import { cachedCatalog, fetchCatalog } from "@/backend/catalogCache";
import { useBackend, useComputers } from "@/backend/session";
import { errorMessage } from "@/backend/types";
import { makeStyles, useTheme } from "@/theme";
import { AccessList, confirmThen, PolicyIcon } from "@/ui/AccessPicker";
import { ContextRow } from "@/ui/ContextRow";
import { ModelPill, ModelSheet } from "@/ui/ModelSheet";
import { MoreButton } from "@/ui/MoreSheet";
import { ConnectionBanner } from "@/ui/ConnectionBanner";
import { AttachmentTray, DictationStatus, MicButton, useAttachments } from "@/ui/ComposerTools";
import { FileMentionList } from "@/ui/FileMentionList";
import { useDictation } from "@/dictation/useDictation";
import { GlassButton } from "@/ui/glass";
import { haptic } from "@/ui/haptics";
import { isAway } from "@/ui/MachineAway";
import { PickerSheet } from "@/ui/PickerSheet";
import { Button, Loading, Panel } from "@/ui/primitives";
import { ProjectGlyph } from "@/ui/sprites";
import { GroupedList, Row } from "@/ui/surfaces";
import Feather from "@expo/vector-icons/Feather";
import * as Crypto from "expo-crypto";
import { router, useLocalSearchParams } from "expo-router";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ActivityIndicator, Platform, Pressable, StyleSheet, Text, TextInput, View } from "react-native";
import { KeyboardAwareScrollView, useKeyboardState, type KeyboardAwareScrollViewRef } from "react-native-keyboard-controller";
import { useSafeAreaInsets } from "react-native-safe-area-context";

const POLL_MS = 800;
/** Worktree creation plus setup scripts can take a while on big repositories. */
const GIVE_UP_MS = 3 * 60_000;

/** The last agent picked on this phone, so the next task starts from it. */
let rememberedPick: { providerId: string; model: string | null } | null = null;

type Phase =
	/** `sessionId`: the session exists but its first turn failed — it can still be opened. */
	| { kind: "editing"; error?: string; sessionId?: string }
	| { kind: "creating"; step: "sending" | "workspace" | "agent" };

export default function NewTaskScreen() {
	const { color } = useTheme();
	const styles = useStyles();
	const backend = useBackend();
	const insets = useSafeAreaInsets();
	const params = useLocalSearchParams<{ repositoryId?: string }>();
	// An iOS sheet already starts below the status bar; Android modals are full screen.
	const topInset = Platform.OS === "ios" ? 8 : insets.top;
	const [catalog, setCatalog] = useState<MobileCatalog | null>(null);
	/** The paired machine the task is made on; null: this computer. */
	const [machineId, setMachineId] = useState<string | null>(null);
	const computers = useComputers();
	const desktopAway = computers?.homeAway ?? false;
	const [loadError, setLoadError] = useState<string | null>(null);
	const [repositoryId, setRepositoryId] = useState<string | null>(null);
	const [prompt, setPrompt] = useState("");
	const [providerId, setProviderId] = useState<string | null>(null);
	const [model, setModel] = useState<string | null>(null);
	const [worktree, setWorktree] = useState(true);
	/** Starts from the desktop's default; null until it is read. */
	const [autoResume, setAutoResume] = useState<boolean | null>(null);
	const [planMode, setPlanMode] = useState(false);
	const [access, setAccess] = useState<AccessPolicy | null>(null);
	const [selection, setSelection] = useState({ start: 0, end: 0 });
	/** Set once after a mention is inserted, to move the cursor past it. */
	const [forcedSelection, setForcedSelection] = useState<{ start: number; end: number } | undefined>();
	const [promptFocused, setPromptFocused] = useState(false);
	const input = useRef<TextInput>(null);
	const scroll = useRef<KeyboardAwareScrollViewRef>(null);
	const [phase, setPhase] = useState<Phase>({ kind: "editing" });
	const [picker, setPicker] = useState<"computer" | "project" | "agent" | "where" | "access" | null>(null);
	const alive = useRef(true);
	const initialized = useRef(false);
	/** Kept while the draft is unchanged, so a retry can't create the task twice. */
	const requestId = useRef<string | null>(null);

	/** The project, agent and model a computer starts with. */
	const startOn = useCallback((place: MobileCatalog, wantedRepository?: string) => {
		setRepositoryId(pickRepository(place, wantedRepository));
		const id = defaultProviderId(place.providers, rememberedPick?.providerId);
		const picked = place.providers.find((p) => p.id === id);
		const remembered = rememberedPick?.providerId === id ? rememberedPick.model : null;
		setProviderId(id);
		setModel(remembered && picked?.models.some((m) => m.id === remembered) ? remembered : defaultModelId(picked));
	}, []);

	const adopt = useCallback(
		(next: MobileCatalog) => {
			setCatalog(next);
			if (initialized.current) return;
			initialized.current = true;
			// Without the desktop, the task starts on a machine that answers.
			const up = backend.computers?.().homeAway ? next.machines?.find((m) => m.reach === "online") : undefined;
			setMachineId(up?.id ?? null);
			startOn(catalogOn(next, up?.id), params.repositoryId);
		},
		[backend, params.repositoryId, startOn],
	);

	const chooseComputer = (id: string | null) => {
		setPicker(null);
		if (id === machineId || !catalog) return;
		setMachineId(id);
		startOn(catalogOn(catalog, id));
	};

	const load = useCallback(async () => {
		setLoadError(null);
		const cached = cachedCatalog(backend);
		if (cached) adopt(cached);
		try {
			const next = await fetchCatalog(backend);
			if (alive.current) adopt(next);
		} catch (error) {
			if (alive.current && !cached) setLoadError(errorMessage(error, "Não consegui ler os projetos do computador."));
		}
	}, [backend, adopt]);

	useEffect(() => {
		alive.current = true;
		void load();
		return () => {
			alive.current = false;
		};
	}, [load]);

	useEffect(() => {
		backend
			.request<{ autoResume?: boolean }>("GET", "/api/v1/usage-limit/settings")
			.then((settings) => {
				if (alive.current) setAutoResume((current) => current ?? settings.autoResume === true);
			})
			.catch(() => {});
	}, [backend]);

	// The files go to the computer the task is made on.
	const attachments = useAttachments(backend, machineId);
	const dictation = useDictation(prompt, setPrompt);
	const attached = attachments.items.map((item) => item.path ?? item.id).join("|");
	useEffect(() => {
		requestId.current = null;
	}, [machineId, repositoryId, prompt, providerId, model, worktree, access, autoResume, planMode, attached]);

	/** The chosen computer's agents and projects. */
	const place = useMemo(() => (catalog ? catalogOn(catalog, machineId) : null), [catalog, machineId]);
	const machines = catalog?.machines ?? [];
	const machine = machines.find((m) => m.id === machineId) ?? null;
	const desktopName = desktopAway && computers ? computers.home.name : "Este Mac";
	const computerName = machine?.name ?? desktopName;
	const provider = useMemo(
		() => place?.providers.find((p) => p.id === providerId) ?? null,
		[place, providerId],
	);
	const repository = place?.repositories.find((r) => r.id === repositoryId) ?? null;
	const projectKey = repository?.projectId ?? null;
	const availableAccess = useMemo(() => accessPolicies(provider), [provider]);

	// The level last picked for this project on this phone, if this agent offers it.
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

	const mention = promptFocused && repositoryId ? findActiveFileMention(prompt, selection.end) : null;
	const insertMention = (path: string) => {
		if (!mention) return;
		const next = applyFileMention(prompt, mention, path);
		setPrompt(next.text);
		setForcedSelection({ start: next.cursor, end: next.cursor });
		setSelection({ start: next.cursor, end: next.cursor });
		// Tapping the list takes focus away; keep typing where the mention ended.
		input.current?.focus();
	};
	const creating = phase.kind === "creating";
	const uploading = attachments.items.some((item) => item.status === "uploading");
	const hasReadyAttachment = attachments.items.some((item) => item.status === "ready");
	/** The chosen computer does not answer: the draft stays, nothing goes. */
	const placeAway = machineId ? isAway(machine?.reach) : desktopAway;
	const ready =
		!placeAway &&
		!!repositoryId &&
		(!!prompt.trim() || hasReadyAttachment) &&
		!uploading &&
		!!provider &&
		providerUnavailableReason(provider) === null;
	const imagesUnsupported =
		provider?.capabilities?.vision === false && attachments.items.some((item) => item.kind === "image");


	const create = async () => {
		if (!ready || creating || !repositoryId || !providerId) return;
		// Dictation never sends by itself; creating stops it with what was heard.
		if (dictation.listening) dictation.stop();
		const id = (requestId.current ??= Crypto.randomUUID());
		rememberedPick = { providerId, model };
		setPhase({ kind: "creating", step: "sending" });
		try {
			let progress = await backend.request<TaskProgress>(
				"POST",
				onMachine("/api/v1/mobile/tasks", machineId),
				taskRequestBody({
					requestId: id,
					repositoryId,
					prompt: attachments.queue.prompt(prompt),
					providerId,
					model,
					worktree,
					access,
					autoResume,
					planMode,
				}),
			);
			const deadline = Date.now() + GIVE_UP_MS;
			while (alive.current && progress.state === "creating") {
				setPhase({ kind: "creating", step: progress.workspaceId ? "agent" : "workspace" });
				if (Date.now() > deadline) {
					setPhase({
						kind: "editing",
						error: "O computador ainda está criando a tarefa. Ela aparece em Agentes quando o agente começar.",
					});
					return;
				}
				await new Promise((resolve) => setTimeout(resolve, POLL_MS));
				progress = await backend.request<TaskProgress>("GET", onMachine(`/api/v1/mobile/tasks/${encodeURIComponent(id)}`, machineId));
			}
			if (!alive.current) return;
			if (progress.state === "started" && progress.sessionId) {
				router.replace({ pathname: "/thread/[id]", params: { id: progress.sessionId } });
				return;
			}
			requestId.current = null;
			setPhase({
				kind: "editing",
				error: progress.error ?? "O computador não conseguiu criar a tarefa.",
				sessionId: progress.sessionId,
			});
		} catch (error) {
			// The id stays: sending again resumes the same creation instead of starting another.
			if (alive.current) setPhase({ kind: "editing", error: errorMessage(error, "Falha ao criar a tarefa.") });
		}
	};

	const repoLabel = repository ? repositoryLabel(repository) : null;
	const close = () => router.back();
	const keyboardOpen = useKeyboardState((keyboard) => keyboard.isVisible);

	return (
		<View style={styles.root}>
			<KeyboardAwareScrollView
				ref={scroll}
				style={{ flex: 1 }}
				contentContainerStyle={[styles.content, { paddingTop: topInset + 64, paddingBottom: insets.bottom + 12 }]}
				keyboardShouldPersistTaps="handled"
				bottomOffset={16}
			>
				<ConnectionBanner backend={backend} />
				{!catalog ? (
					loadError ? (
						<Panel tone="danger">
							<Text style={styles.error}>{loadError}</Text>
							<Button label="Tentar de novo" variant="ghost" style={{ marginTop: 12 }} onPress={() => void load()} />
						</Panel>
					) : (
						<Loading />
					)
				) : catalog.repositories.length === 0 && machines.length === 0 ? (
					<Panel>
						<Text style={styles.body}>Nenhum projeto no computador. Adicione um pelo app do DCC no computador.</Text>
					</Panel>
				) : (
					<>
						{/* While typing, the mascot and rows step aside so the composer clears the keyboard. */}
						<View style={[styles.hero, keyboardOpen && styles.heroTyping]}>
							{repository && !keyboardOpen ? (
								<ProjectGlyph
									icon={repository.icon === "logo" ? repository.logo : repository.icon}
									color={repository.color}
									seed={repository.rootPath}
									size={72}
									active={creating}
								/>
							) : null}
							{keyboardOpen ? null : (
								<Text style={styles.heroTitle} accessibilityRole="header">
									O que vamos fazer?
								</Text>
							)}
						</View>

						{keyboardOpen ? null : (
							<View style={styles.rows}>
								{machines.length > 0 || placeAway ? (
									<ContextRow
										leading={<Feather name={machine ? "server" : "monitor"} size={17} color={color.mute} />}
										label={computerName}
										detail={placeAway ? "fora do ar" : null}
										accessibilityLabel={`Computador: ${computerName}${placeAway ? ", fora do ar" : ""}. Trocar`}
										onPress={creating ? undefined : () => setPicker("computer")}
									/>
								) : null}
								<ContextRow
									leading={
										repository ? (
											<ProjectGlyph
												icon={repository.icon === "logo" ? repository.logo : repository.icon}
												color={repository.color}
												seed={repository.rootPath}
												size={20}
											/>
										) : (
											<Feather name="folder" size={17} color={color.mute} />
										)
									}
									label={repoLabel ?? (place?.repositories.length ? "Escolha o projeto" : "Nenhum projeto nesse computador")}
									accessibilityLabel={`Projeto: ${repoLabel ?? "nenhum"}. Trocar`}
									onPress={creating || !place?.repositories.length ? undefined : () => setPicker("project")}
								/>
								<ContextRow
									leading={<Feather name={worktree ? "git-branch" : "folder"} size={17} color={color.mute} />}
									label={worktree ? "Novo worktree" : "Checkout atual"}
									detail={worktree && repository?.baseBranch ? `a partir de ${repository.baseBranch}` : null}
									accessibilityLabel={`Onde roda: ${worktree ? "novo worktree" : "checkout atual"}. Trocar`}
									onPress={creating ? undefined : () => setPicker("where")}
								/>
								{provider ? (
									<ContextRow
										leading={<PolicyIcon policy={access} size={16} />}
										label={availableAccess.length > 0 && access ? accessLabel(access) : t("composer.approval.managed")}
										accessibilityLabel={`Acesso: ${access ? accessLabel(access) : "o agente decide"}. Trocar`}
										onPress={creating || availableAccess.length === 0 ? undefined : () => setPicker("access")}
									/>
								) : null}
							</View>
						)}

						{phase.kind === "editing" && phase.error ? (
							<Panel tone="danger">
								<Text style={styles.error}>{phase.error}</Text>
								{phase.sessionId ? (
									<Button
										label="Abrir a conversa"
										variant="ghost"
										style={{ marginTop: 12 }}
										onPress={() => router.replace({ pathname: "/thread/[id]", params: { id: phase.sessionId! } })}
									/>
								) : null}
							</Panel>
						) : null}

						{mention && repositoryId ? (
							<FileMentionList
								backend={backend}
								scope={{ repositoryId }}
								machineId={machineId}
								query={mention.query}
								onPick={insertMention}
							/>
						) : null}

						<View style={styles.composer}>
							<TextInput
								ref={input}
								value={prompt}
								onChangeText={setPrompt}
								selection={forcedSelection}
								onSelectionChange={(event) => {
									setSelection(event.nativeEvent.selection);
									setForcedSelection(undefined);
								}}
								onFocus={() => {
									setPromptFocused(true);
									// Bring the send row up with the keyboard, not just the caret.
									setTimeout(() => scroll.current?.scrollToEnd({ animated: true }), 300);
								}}
								onBlur={() => setPromptFocused(false)}
								placeholder="Descreva a tarefa… use @ para citar um arquivo"
								placeholderTextColor={color.faint}
								style={styles.prompt}
								multiline
								textAlignVertical="top"
								// Requests carry identifiers and commands; autocorrect mangles them.
								autoCorrect={false}
								editable={!creating && !dictation.listening}
								accessibilityLabel="Pedido para o agente"
							/>
							<AttachmentTray attachments={attachments} />
							{imagesUnsupported ? <Text style={styles.hint}>{t("composer.attachments.imagesUnsupported")}</Text> : null}
							<DictationStatus dictation={dictation} />
							{planMode || autoResume ? (
								<Text style={styles.flags} numberOfLines={1}>
									{[planMode ? "Planeja antes de editar" : null, autoResume ? "Retoma após o limite" : null]
										.filter(Boolean)
										.join(" · ")}
								</Text>
							) : null}
							<View style={styles.actions}>
								<MoreButton
									attachments={attachments}
									disabled={creating}
									toggles={[
										{
											label: "Planejar antes de editar",
											hint: "O agente mostra o plano e espera seu OK",
											value: planMode,
											onChange: setPlanMode,
										},
										{
											label: "Retomar sozinho após o limite",
											hint: "Continua quando o limite do plano voltar",
											value: autoResume === true,
											onChange: setAutoResume,
										},
									]}
								/>
								{provider ? (
									<ModelPill
										providers={place?.providers ?? []}
										pick={{ providerId: provider.id, model, effort: null, fast: false }}
										// The desktop does not take an effort when it creates a task yet.
										showEffort={false}
										disabled={creating}
										onPress={() => setPicker("agent")}
									/>
								) : null}
								<View style={{ flex: 1, minWidth: 0 }}>
									{creating ? (
										<Text style={styles.progress} numberOfLines={1}>
											{CREATING_TEXT[phase.step]}
										</Text>
									) : null}
								</View>
								<MicButton dictation={dictation} disabled={creating} />
								<Pressable
									onPress={() => {
										haptic("success");
										void create();
									}}
									disabled={!ready || creating}
									accessibilityRole="button"
									accessibilityLabel="Criar tarefa"
									accessibilityState={{ disabled: !ready || creating, busy: creating }}
									style={({ pressed }) => [styles.send, (!ready || creating) && { opacity: 0.4 }, pressed && { opacity: 0.8 }]}
								>
									{creating ? (
										<ActivityIndicator size="small" color={color.accentInk} />
									) : (
										<Feather name="arrow-up" size={20} color={color.accentInk} />
									)}
								</Pressable>
							</View>
						</View>
					</>
				)}
			</KeyboardAwareScrollView>

			<View style={[styles.topBar, { top: topInset + 8 }]}>
				<GlassButton icon="x" accessibilityLabel="Fechar" onPress={close} />
				<Text style={styles.topTitle}>Nova tarefa</Text>
				<View style={{ width: 44 }} />
			</View>

			<PickerSheet visible={picker === "computer"} title="Computador" onClose={() => setPicker(null)}>
				<GroupedList inset={54}>
					<Row
						onPress={
							desktopAway
								? undefined
								: () => {
										haptic("select");
										chooseComputer(null);
									}
						}
						dimmed={desktopAway}
						leading={<Feather name="monitor" size={18} color={color.mute} />}
						title={desktopName}
						detail={desktopAway ? "fora do ar" : undefined}
						trailing={machineId === null ? <Feather name="check" size={18} color={color.accent} /> : null}
					/>
					{machines.map((option) => (
						<Row
							key={option.id}
							// Away: listed, but no task can be made there (Orca: "Offline").
							onPress={
								isAway(option.reach)
									? undefined
									: () => {
											haptic("select");
											chooseComputer(option.id);
										}
							}
							dimmed={isAway(option.reach)}
							leading={<Feather name="server" size={18} color={color.mute} />}
							title={option.name}
							detail={reachText(option)}
							trailing={option.id === machineId ? <Feather name="check" size={18} color={color.accent} /> : null}
						/>
					))}
				</GroupedList>
			</PickerSheet>

			<PickerSheet visible={picker === "project"} title="Projeto" onClose={() => setPicker(null)}>
				<GroupedList inset={54}>
					{(place?.repositories ?? []).map((repo) => (
						<Row
							key={repo.id}
							onPress={() => {
								haptic("select");
								setRepositoryId(repo.id);
								setPicker(null);
							}}
							leading={
								<ProjectGlyph icon={repo.icon === "logo" ? repo.logo : repo.icon} color={repo.color} seed={repo.rootPath} size={30} />
							}
							title={repositoryLabel(repo)}
							trailing={repo.id === repositoryId ? <Feather name="check" size={18} color={color.accent} /> : null}
						/>
					))}
				</GroupedList>
			</PickerSheet>

			<PickerSheet visible={picker === "where"} title="Onde roda" onClose={() => setPicker(null)}>
				<GroupedList inset={54}>
					{[
						{ on: true, icon: "git-branch" as const, title: "Novo worktree", detail: repository?.baseBranch ? `Uma cópia isolada a partir de ${repository.baseBranch}` : "Uma cópia isolada do projeto" },
						{ on: false, icon: "folder" as const, title: "Checkout atual", detail: "Edita direto a pasta do projeto no computador" },
					].map((option) => (
						<Row
							key={option.title}
							onPress={() => {
								haptic("select");
								setWorktree(option.on);
								setPicker(null);
							}}
							leading={<Feather name={option.icon} size={18} color={color.mute} />}
							title={option.title}
							detail={option.detail}
							trailing={worktree === option.on ? <Feather name="check" size={18} color={color.accent} /> : null}
						/>
					))}
				</GroupedList>
			</PickerSheet>

			<ModelSheet
				visible={picker === "agent"}
				providers={place?.providers ?? []}
				value={provider ? { providerId: provider.id, model, effort: null, fast: false } : null}
				showEffort={false}
				onChange={(next) => {
					setProviderId(next.providerId);
					setModel(next.model);
				}}
				onClose={() => setPicker(null)}
			/>

			<PickerSheet visible={picker === "access"} title="Acesso" onClose={() => setPicker(null)}>
				<AccessList
					available={availableAccess}
					value={access}
					onPick={(policy) => {
						setPicker(null);
						// iOS drops an alert raised while a modal is still closing.
						setTimeout(() => confirmThen(policy, access, chooseAccess), policy === "full_access" ? 350 : 0);
					}}
				/>
			</PickerSheet>
		</View>
	);
}

const CREATING_TEXT = {
	sending: "Enviando ao computador…",
	workspace: "Criando o workspace…",
	agent: "Abrindo o agente…",
} as const;

/** What the computer knows of a paired machine now. */
function reachText(machine: CatalogMachine): string {
	switch (machine.reach) {
		case "online":
			return "conectada";
		case "connecting":
			return "conectando";
		case "away":
			return "fora do ar";
	}
}

/** The project of the most recently touched workspace, unless one was asked for. */
function pickRepository(catalog: MobileCatalog, wanted?: string): string | null {
	if (wanted && catalog.repositories.some((r) => r.id === wanted)) return wanted;
	const recent = [...catalog.workspaces]
		.filter((w) => w.state !== "archived")
		.sort((a, b) => (b.updatedAt ?? "").localeCompare(a.updatedAt ?? ""))[0];
	const byRecent = recent && catalog.repositories.find((r) => r.rootPath === recent.rootPath);
	return (byRecent ?? catalog.repositories[0])?.id ?? null;
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		root: { flex: 1, backgroundColor: color.bg },
		content: { flexGrow: 1, paddingHorizontal: 12, gap: 14 },
		body: { color: color.mute, fontSize: 13, lineHeight: 19 },
		error: { color: color.danger, fontSize: 12, lineHeight: 17 },
		hint: { color: color.mute, fontSize: 12, lineHeight: 17, paddingHorizontal: 8 },
		hero: { alignItems: "center", gap: 14, paddingTop: 24 },
		heroTyping: { paddingTop: 0 },
		heroTitle: { color: color.fg, fontSize: 26, lineHeight: 31, fontWeight: "700", letterSpacing: -0.6, textAlign: "center" },
		rows: { paddingHorizontal: 8, marginTop: 8, flexGrow: 1 },
		composer: {
			borderRadius: 28,
			paddingHorizontal: 10,
			paddingTop: 14,
			paddingBottom: 10,
			gap: 10,
			backgroundColor: color.panel,
			borderWidth: StyleSheet.hairlineWidth,
			borderColor: color.border,
			shadowColor: color.shadow,
			shadowOpacity: 1,
			shadowRadius: 24,
			shadowOffset: { width: 0, height: 10 },
		},
		prompt: {
			minHeight: 96,
			maxHeight: 240,
			color: color.fg,
			fontSize: 16,
			lineHeight: 23,
			paddingHorizontal: 6,
			paddingTop: 0,
			paddingBottom: 0,
		},
		flags: { color: color.mute, fontSize: 12, paddingHorizontal: 6 },
		actions: { flexDirection: "row", alignItems: "center", gap: 8 },
		progress: { color: color.mute, fontSize: 12, textAlign: "right", paddingRight: 4 },
		send: { width: 40, height: 40, borderRadius: 20, alignItems: "center", justifyContent: "center", backgroundColor: color.accent },
		topBar: { position: "absolute", left: 16, right: 16, flexDirection: "row", alignItems: "center", justifyContent: "space-between" },
		topTitle: { color: color.fg, fontSize: 15, fontWeight: "600" },
	}),
);
