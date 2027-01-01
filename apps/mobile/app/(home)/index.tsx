import {
	inScope,
	noProjectLabel,
	scopeTriage,
	triageGroups,
	triageWithAttention,
	type NeedsYouRow,
	type SessionSearchResult,
} from "@dcc/mobile-core";
import { useAgentRequests } from "@/backend/agentRequests";
import { useTeams } from "@/backend/residentAgents";
import { useBackend, useComputers } from "@/backend/session";
import { useTaskProposals } from "@/backend/taskProposals";
import { pendingKey, useHomeData } from "@/screens/homeData";
import { loadHomePage, saveHomePage, type HomePage } from "@/screens/homePage";
import { useHomeScope, useProjectDiff } from "@/screens/homeScope";
import { NewTaskComposer } from "@/screens/newTask/Composer";
import { CreatingRow, FailedCreation } from "@/screens/newTask/CreationRows";
import { Dock } from "@/screens/newTask/Dock";
import { useNewTask } from "@/screens/newTask/NewTaskProvider";
import { useNewTaskDraft } from "@/screens/newTask/useNewTaskDraft";
import { openConversation, TeamPage } from "@/screens/TeamPage";
import { AgentRequestHeader, AttentionCard, NeedsYouCard, RecentRow, RunningRow } from "@/screens/rows";
import { alpha, makeStyles, useTheme } from "@/theme";
import { AgentRequestCard } from "@/ui/AgentRequestCard";
import { ConversationGlyph } from "@/ui/ConversationGlyph";
import { ConnectionBanner } from "@/ui/ConnectionBanner";
import { GlassButton, GlassPill } from "@/ui/glass";
import { haptic } from "@/ui/haptics";
import { NobodyLine } from "@/ui/NobodyLine";
import { EmptyState, Loading, Mono, Panel, SectionLabel } from "@/ui/primitives";
import { ProjectGlyph } from "@/ui/sprites";
import { EdgeFade, GroupedList } from "@/ui/surfaces";
import { TaskProposalCard } from "@/ui/TaskProposalCard";
import Feather from "@expo/vector-icons/Feather";
import { router } from "expo-router";
import { useEffect, useMemo, useRef, useState } from "react";
import Animated, { LinearTransition } from "react-native-reanimated";
import { Pressable, RefreshControl, ScrollView, StyleSheet, Text, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

/**
 * The one home, in two pages: "Equipe" — the Coordinator and the team, each
 * with what it does now (`TeamPage`) — and "Tarefas" — what needs you, what
 * is running and what just finished, for every project or the one picked in
 * the scope chip. It opens on the team and remembers the page. The dock at
 * the bottom writes to the Coordinator or starts a task; over the team a
 * line says how many tasks need you.
 */
export default function HomeScreen() {
	const insets = useSafeAreaInsets();
	const { color } = useTheme();
	const styles = useStyles();
	const backend = useBackend();
	const computers = useComputers();
	const nobody = !!computers?.nobody;
	const { shown } = useTeams();
	const { scan, attention, refreshing, refresh, respond, resolving, showNotice, error, notice, dismissNotice } = useHomeData();
	const { projects, project, conversations, workspaces } = useHomeScope();
	const newTask = useNewTask();
	const draft = useNewTaskDraft(project?.repositoryId ?? null, conversations);
	const diff = useProjectDiff(project);
	const agentRequests = useAgentRequests();
	const taskProposals = useTaskProposals();
	const [page, setPage] = useState<HomePage>("team");
	useEffect(() => {
		void loadHomePage().then(setPage);
	}, []);
	const show = (next: HomePage) => {
		if (next === page) return;
		haptic("select");
		setPage(next);
		saveHomePage(next);
	};

	// The composer writes tasks: opened from the project sheet, it brings their page.
	useEffect(() => {
		if (newTask.open) setPage("tasks");
	}, [newTask.open]);

	const groups = useMemo(() => {
		if (!scan) return null;
		const waiting = new Set(agentRequests.requests.map((r) => r.sessionId));
		const all = attention
			? triageWithAttention(scan, attention, waiting)
			: fromScan(scan, waiting);
		return scopeTriage(all, workspaces);
	}, [scan, attention, agentRequests.requests, workspaces]);

	const workspaceOf = useMemo(() => {
		const map = new Map<string, string | null>();
		for (const s of scan?.sessions ?? []) map.set(s.sessionId, s.workspaceId);
		return map;
	}, [scan]);
	const sessionById = useMemo(() => new Map((scan?.sessions ?? []).map((s) => [s.sessionId, s])), [scan]);
	const projectOf = useMemo(
		() => new Map((projects ?? []).flatMap((p) => p.combs.map((c) => [c.id, p] as const))),
		[projects],
	);
	const requests = agentRequests.requests.filter((r) => inScope(workspaceOf.get(r.sessionId), workspaces));
	const proposals = taskProposals.proposals.filter((p) => inScope(workspaceOf.get(p.parentSessionId), workspaces));

	const needsYouCount = (groups?.needsYou.length ?? 0) + requests.length + proposals.length;
	const creating = newTask.creations.filter((c) => c.error === null);
	const refused = newTask.creations.filter((c) => c.error !== null);
	const runningCount = (groups?.running.length ?? 0) + creating.length;
	const empty = groups && needsYouCount + runningCount + refused.length + groups.recent.length === 0;
	const topSpace = insets.top + 64;
	// A task just sent shows itself, even under a full "Precisa de você".
	const list = useRef<ScrollView>(null);
	const sections = useRef({ all: 0, running: 0 });
	const sent = creating[0]?.id;
	const lastRefused = refused[0]?.id;
	useEffect(() => {
		if (!sent && !lastRefused) return;
		// Once its row is laid out. A refused one is said above everything else.
		const timer = setTimeout(() => {
			const { all, running } = sections.current;
			list.current?.scrollTo({ y: Math.max(0, all + (sent ? running : 0) - topSpace - 12), animated: true });
		}, 300);
		return () => clearTimeout(timer);
	}, [sent, lastRefused, topSpace]);
	/** Nobody there reads what is written: a team lives on one computer, a task goes to any. */
	const unread = page === "team" ? shown.away : nobody;
	const bottomSpace = insets.bottom + 92;

	return (
		<View style={styles.root}>
			<ScrollView
				ref={list}
				contentContainerStyle={[styles.content, { paddingTop: topSpace, paddingBottom: bottomSpace + 24 }]}
				keyboardShouldPersistTaps="handled"
				scrollIndicatorInsets={{ top: topSpace - insets.top, bottom: bottomSpace - insets.bottom }}
				refreshControl={
					<RefreshControl refreshing={refreshing && !!scan} onRefresh={() => void refresh()} tintColor={color.mute} progressViewOffset={topSpace} />
				}
			>
				<ConnectionBanner backend={backend} />
				{error && !nobody ? (
					<Panel tone="danger" style={styles.message}>
						<Text style={styles.errorText}>{error}</Text>
					</Panel>
				) : null}
				{notice ? (
					<Pressable onPress={dismissNotice}>
						<Panel style={styles.message}>
							<Text style={styles.noticeText}>{notice}</Text>
						</Panel>
					</Pressable>
				) : null}

				<View style={styles.heading}>
					<View style={styles.pages} accessibilityRole="tablist">
						{(["team", "tasks"] as const).map((id) => (
							<Pressable
								key={id}
								onPress={() => show(id)}
								accessibilityRole="tab"
								accessibilityState={{ selected: page === id }}
								style={[styles.pageTab, page === id && styles.pageTabOn]}
							>
								<Text style={[styles.pageText, page === id && styles.pageTextOn]}>{id === "team" ? "Equipe" : "Tarefas"}</Text>
							</Pressable>
						))}
					</View>
					{diff && page === "tasks" ? <DiffLine diff={diff} /> : null}
					{nobody && computers ? <NobodyLine computers={computers} list={page === "tasks" && !!groups} /> : null}
					{page === "tasks" && !nobody ? <Summary needsYou={needsYouCount} running={runningCount} loaded={!!groups} /> : null}
				</View>

				{page === "team" ? (
					<TeamPage>
						{needsYouCount > 0 ? (
							<Pressable onPress={() => show("tasks")} accessibilityRole="button" style={styles.moreWaiting}>
								<Text style={styles.moreWaitingText}>
									{needsYouCount} {needsYouCount === 1 ? "tarefa precisa" : "tarefas precisam"} de você
								</Text>
								<Feather name="chevron-right" size={15} color={color.wait} />
							</Pressable>
						) : null}
					</TeamPage>
				) : !groups ? (
					nobody ? null : <Loading />
				) : empty && conversations ? (
					<EmptyState icon="message-circle" title="Nenhuma conversa ainda">
						Pergunte ou peça qualquer coisa aqui embaixo, sem repositório.
					</EmptyState>
				) : empty ? (
					<EmptyState icon="sun" title={project ? `Nada em ${project.name} ainda` : "Nada por aqui"}>
						Peça uma tarefa aqui embaixo, ou comece uma no computador.
					</EmptyState>
				) : (
					<Animated.View
						layout={LinearTransition.duration(220)}
						style={styles.sections}
						onLayout={(event) => (sections.current.all = event.nativeEvent.layout.y)}
					>
						{refused.length > 0 ? (
							<View style={styles.cards}>
								{refused.map((creation) => (
									<FailedCreation
										key={creation.id}
										creation={creation}
										onRetry={() => newTask.retry(creation)}
										onDiscard={() => newTask.discard(creation.id)}
									/>
								))}
							</View>
						) : null}
						{needsYouCount > 0 ? (
							<View>
								<SectionLabel tone="wait" count={needsYouCount}>
									Precisa de você
								</SectionLabel>
								<Animated.View layout={LinearTransition.duration(220)} style={styles.cards}>
									{requests.map((request) => (
										<AgentRequestCard
											key={request.requestId}
											request={request}
											busy={agentRequests.answering.has(request.requestId)}
											header={<AgentRequestHeader sessionId={request.sessionId} thread={sessionById.get(request.sessionId) ?? null} />}
											onRespond={(answer) => {
												haptic("success");
												void agentRequests.respond(request, answer).then((text) => text && showNotice(text));
											}}
										/>
									))}
									{proposals.map((proposal) => (
										<TaskProposalCard
											key={proposal.id}
											proposal={proposal}
											busy={taskProposals.answering.has(proposal.id)}
											header={
												<AgentRequestHeader
													sessionId={proposal.parentSessionId}
													thread={sessionById.get(proposal.parentSessionId) ?? null}
												/>
											}
											onAnswer={(action) => {
												haptic("select");
												void taskProposals.answer(proposal, action).then((text) => text && showNotice(text));
											}}
										/>
									))}
									{groups.needsYou.map((row) =>
										row.pending ? (
											<NeedsYouCard
												key={pendingKey(row.pending)}
												item={row.pending}
												resolving={resolving.has(pendingKey(row.pending))}
												onRespond={(choice) => {
													haptic(choice === "deny" ? "warning" : "success");
													void respond(row.pending!, choice);
												}}
											/>
										) : (
											<AttentionCard key={`${row.entry.workspaceId}/${row.entry.reason}`} row={row} />
										),
									)}
								</Animated.View>
							</View>
						) : null}
						{runningCount > 0 ? (
							<View onLayout={(event) => (sections.current.running = event.nativeEvent.layout.y)}>
								<SectionLabel tone="live">Rodando</SectionLabel>
								<GroupedList inset={56}>
									{creating.map((creation) => (
										<CreatingRow key={creation.id} creation={creation} />
									))}
									{groups.running.map((s) => (
										<RunningRow key={s.sessionId} session={s} />
									))}
								</GroupedList>
							</View>
						) : null}
						{groups.recent.length > 0 ? (
							<View>
								<SectionLabel>Recentes</SectionLabel>
								<GroupedList inset={44}>
									{groups.recent.map((s) => (
										<RecentRow key={s.sessionId} session={s} status={scan?.statuses.get(s.sessionId)} dated={nobody} oneLine project={s.workspaceId ? projectOf.get(s.workspaceId) : null} />
									))}
								</GroupedList>
							</View>
						) : null}
					</Animated.View>
				)}
			</ScrollView>

			<EdgeFade edge="top" height={topSpace + 28} solid={(insets.top + 50) / (topSpace + 28)} />
			<EdgeFade edge="bottom" height={bottomSpace + 24} solid={0.55} />

			<View style={[styles.topBar, { top: insets.top + 6 }]}>
				<GlassPill
					onPress={() => router.push("/scope")}
					accessibilityLabel={`Projeto: ${conversations ? noProjectLabel() : (project?.name ?? "todos os projetos")}. Trocar`}
					style={styles.scopePill}
				>
					{project ? (
						<ProjectGlyph icon={project.icon} color={project.color} seed={project.rootPath} size={26} />
					) : conversations ? (
						<ConversationGlyph size={26} />
					) : (
						<View style={styles.allGlyph}>
							<Feather name="layers" size={14} color={color.mute} />
						</View>
					)}
					<Text style={styles.scopeText} numberOfLines={1}>
						{conversations ? noProjectLabel() : (project?.name ?? "Todos os projetos")}
					</Text>
					<Feather name="chevron-down" size={15} color={color.mute} />
				</GlassPill>
				<GlassButton icon="settings" tint={color.mute} accessibilityLabel="Ajustes" onPress={() => router.push("/settings")} />
			</View>

			{newTask.open ? null : (
				<View style={[styles.dock, { bottom: insets.bottom + 10 }]}>
					{page === "team" ? (
						<Dock
							icon="message-circle"
							text="Escreva para o Coordenador"
							trailing="arrow-up-right"
							disabled={unread}
							accessibilityLabel="Escrever para o Coordenador"
							onPress={() => openConversation(shown.id)}
						/>
					) : (
						<Dock
							icon="plus"
							text={conversations ? "Conversar sem projeto…" : project ? `Pedir algo em ${project.name}…` : "Pedir uma nova tarefa…"}
							draft={draft.empty ? null : draft.prompt.trim() || "Anexos sem texto"}
							disabled={unread}
							accessibilityLabel={conversations ? "Conversar sem projeto" : `Nova tarefa${project ? ` em ${project.name}` : ""}`}
							onPress={() => newTask.start()}
						/>
					)}
				</View>
			)}
			{newTask.open ? <NewTaskComposer draft={draft} /> : null}
		</View>
	);
}

/** "⑂ feat/x · 3 arquivos +42 −8" for one worktree, "2 worktrees · …" for several. */
function DiffLine({ diff }: { diff: NonNullable<ReturnType<typeof useProjectDiff>> }) {
	const { color } = useTheme();
	const styles = useStyles();
	const where = diff.branch ?? `${diff.worktrees} worktrees`;
	return (
		<View style={styles.diffLine} accessibilityLabel={`${where}: ${diff.files} arquivos alterados, ${diff.additions} linhas a mais, ${diff.deletions} a menos`}>
			<Feather name="git-branch" size={12} color={color.mute} />
			<Mono style={styles.diffText} numberOfLines={1}>
				{where} · {diff.files === 0 ? "sem mudanças" : `${diff.files} ${diff.files === 1 ? "arquivo" : "arquivos"}`}
				{diff.files > 0 ? (
					<>
						{" "}
						<Text style={{ color: color.accent }}>+{diff.additions}</Text> <Text style={{ color: color.danger }}>−{diff.deletions}</Text>
					</>
				) : null}
			</Mono>
		</View>
	);
}

/** "2 precisam de você · 1 rodando", or a calm line when nothing waits. */
function Summary({ needsYou, running, loaded }: { needsYou: number; running: number; loaded: boolean }) {
	const { color } = useTheme();
	const styles = useStyles();
	if (!loaded) return null;
	if (needsYou + running === 0) return <Text style={styles.summary}>Nenhum agente esperando você.</Text>;
	return (
		<Text style={styles.summary}>
			{needsYou > 0 ? (
				<Text style={{ color: color.wait, fontWeight: "600" }}>
					{needsYou} {needsYou === 1 ? "precisa" : "precisam"} de você
				</Text>
			) : null}
			{needsYou > 0 && running > 0 ? " · " : null}
			{running > 0 ? <Text style={{ color: color.accent, fontWeight: "600" }}>{running} rodando</Text> : null}
		</Text>
	);
}

/** A desktop without the attention route: permissions and questions from the scan. */
function fromScan(scan: NonNullable<ReturnType<typeof useHomeData>["scan"]>, waiting: ReadonlySet<string>) {
	const base = triageGroups(scan);
	return {
		needsYou: base.needsYou.map(
			(pending): NeedsYouRow => ({
				entry: {
					workspaceId: pending.thread.workspaceId ?? "",
					reason: pending.choices.length > 0 ? "permission" : "input",
					count: null,
					returnedAt: pending.at,
					completedAt: null,
					sessionId: pending.thread.sessionId,
				},
				thread: pending.thread,
				pending,
			}),
		),
		// A thread waiting on a Browser/computer-use answer is not "running".
		running: base.running.filter((s: SessionSearchResult) => !waiting.has(s.sessionId)),
		recent: base.recent.filter((s: SessionSearchResult) => !waiting.has(s.sessionId)),
	};
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		root: { flex: 1, backgroundColor: color.bg },
		content: { paddingHorizontal: 16 },
		message: { marginBottom: 12, paddingVertical: 10 },
		errorText: { color: color.danger, fontSize: 12, lineHeight: 17 },
		noticeText: { color: color.mute, fontSize: 12, lineHeight: 17 },
		heading: { paddingHorizontal: 4, marginTop: 6, marginBottom: 18, gap: 6 },
		pages: { flexDirection: "row", padding: 2, borderRadius: 10, backgroundColor: color.chip, marginBottom: 8 },
		pageTab: { flex: 1, alignItems: "center", paddingVertical: 6, borderRadius: 8 },
		pageTabOn: { backgroundColor: color.panel, shadowColor: "#000", shadowOpacity: 0.12, shadowRadius: 3, shadowOffset: { width: 0, height: 1 } },
		pageText: { color: color.mute, fontSize: 13, fontWeight: "500" },
		pageTextOn: { color: color.fg },
		summary: { color: color.mute, fontSize: 14 },
		diffLine: { flexDirection: "row", alignItems: "center", gap: 6, marginBottom: 2 },
		diffText: { color: color.mute, fontSize: 12, flexShrink: 1 },
		sections: { gap: 26 },
		cards: { gap: 10 },
		moreWaiting: {
			flexDirection: "row",
			alignItems: "center",
			justifyContent: "space-between",
			minHeight: 44,
			paddingHorizontal: 16,
			borderRadius: 16,
			backgroundColor: alpha(color.waitFill, 0.1),
		},
		moreWaitingText: { color: color.wait, fontSize: 14, fontWeight: "600" },
		topBar: { position: "absolute", left: 16, right: 16, flexDirection: "row", alignItems: "center", justifyContent: "space-between", gap: 12 },
		scopePill: { paddingLeft: 9, paddingRight: 14, maxWidth: 280 },
		scopeText: { color: color.fg, fontSize: 15, fontWeight: "600", letterSpacing: -0.2, flexShrink: 1 },
		allGlyph: { width: 26, height: 26, borderRadius: 8, alignItems: "center", justifyContent: "center", backgroundColor: color.chip },
		dock: { position: "absolute", left: 16, right: 16, gap: 8 },
	}),
);
