/**
 * Delivering a task from the phone, as a sheet over the thread. On top, the
 * trail (Commit → Enviado → PR → Checks → Merge) and one card with the next
 * step and only what it asks for; the step's button rides at the bottom,
 * with at most one alternative. Failing checks go back to the task's agent.
 * The files follow, then the quiet actions (bring the base in, complete,
 * archive). Pushing, merging, syncing and archiving ask first; conflicts
 * stay on the computer. A task of several projects lists them on top and
 * delivers the one picked.
 */
import {
	deliveryStage,
	fixChecksPrompt,
	projectsSettled,
	queuePath,
	stageActionLabel,
	stageAmongProjects,
	t,
	workspaceDiffStat,
	type DeliveryForge,
	type DeliverySummary,
	type SessionSearchResult,
	type StageActionId,
} from "@dcc/mobile-core";
import { useBackend } from "@/backend/session";
import { ApiError, errorMessage } from "@/backend/types";
import { makeStyles, useTheme } from "@/theme";
import { FileList } from "@/ui/delivery/FileList";
import { ProjectList } from "@/ui/delivery/ProjectList";
import { deliveryPath, useTaskProjects } from "@/ui/delivery/useTaskProjects";
import { MoreActions } from "@/ui/delivery/MoreActions";
import { CommitFields, FailedChecks, PullRequestFields, PullRequestLink, StageCard } from "@/ui/delivery/StageCard";
import { DeliveryTrail } from "@/ui/delivery/Trail";
import { haptic } from "@/ui/haptics";
import { Button, Loading, Mono, Panel } from "@/ui/primitives";
import { SheetHeader, SheetScroll } from "@/ui/surfaces";
import { router, useLocalSearchParams } from "expo-router";
import { useCallback, useEffect, useRef, useState } from "react";
import { Alert, Linking, Pressable, StyleSheet, Text, View } from "react-native";
import { KeyboardStickyView } from "react-native-keyboard-controller";
import { useSafeAreaInsets } from "react-native-safe-area-context";

/** Pushes and PRs run hooks, checks and the forge on the computer. */
const SLOW = { timeoutMs: 180_000 };

type Busy = StageActionId | "sync-base" | "archive" | null;

export default function DeliveryScreen() {
	const { id } = useLocalSearchParams<{ id: string }>();
	const taskId = String(id);
	const task = useTaskProjects(taskId);
	const [shown, setShown] = useState(taskId);
	// Each project starts from its own fields.
	return <ProjectDelivery key={shown} workspaceId={shown} task={task} onShow={setShown} />;
}

function ProjectDelivery({
	workspaceId,
	task,
	onShow,
}: {
	workspaceId: string;
	task: ReturnType<typeof useTaskProjects>;
	onShow: (workspaceId: string) => void;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const params = useLocalSearchParams<{ id: string; session?: string; title?: string; origin?: string }>();
	const backend = useBackend();
	const insets = useSafeAreaInsets();
	const { projects, reads, keep } = task;
	const known = reads[workspaceId];
	const [summary, setSummary] = useState<DeliverySummary | null>(known?.summary ?? null);
	const [forge, setForge] = useState<DeliveryForge | null>(known?.forge ?? null);
	const [forgeLoading, setForgeLoading] = useState(true);
	const [error, setError] = useState<string | null>(null);
	const [notice, setNotice] = useState<string | null>(null);
	const [busy, setBusy] = useState<Busy>(null);
	const [message, setMessage] = useState(known?.summary.commitMessage ?? "");
	/** Null until "+ Detalhes" opens the field. */
	const [body, setBody] = useState<string | null>(null);
	const [behind, setBehind] = useState<string | null>(null);
	const [draft, setDraft] = useState(false);
	const [prTitle, setPrTitle] = useState("");
	const [prBody, setPrBody] = useState("");
	/** The footer floats over the list; the list ends above it. */
	const [footerHeight, setFooterHeight] = useState(100);
	const base = deliveryPath(workspaceId);

	const load = useCallback(async () => {
		let read: DeliverySummary | null = null;
		try {
			const next = await backend.request<DeliverySummary>("GET", base);
			read = next;
			setSummary(next);
			setMessage(next.commitMessage);
			setError(null);
		} catch (err) {
			setError(errorMessage(err, "Não deu para ler o git da tarefa."));
		}
		setForgeLoading(true);
		try {
			const next = await backend.request<DeliveryForge>("GET", `${base}/forge`, undefined, { timeoutMs: 60_000 });
			setForge(next);
			if (read) keep(workspaceId, { summary: read, forge: next });
			setPrTitle((current) => current || next.requestTitle || "");
		} catch {
			setForge(null);
			if (read) keep(workspaceId, { summary: read, forge: null });
		} finally {
			setForgeLoading(false);
		}
	}, [backend, base, keep, workspaceId]);

	useEffect(() => {
		void load();
	}, [load]);

	/** What the desktop answered to the last action that worked. */
	const last = useRef<unknown>(null);
	const run = async (what: Busy, action: string, payload?: unknown, done?: string) => {
		setBusy(what);
		setNotice(null);
		try {
			const answer = await backend.request<unknown>("POST", `${base}/${action}`, payload, SLOW);
			haptic("success");
			setBehind(null);
			if (done) setNotice(done);
			last.current = answer;
			return true;
		} catch (err) {
			const code = err instanceof ApiError ? (err.body as { error?: { code?: string; outcome?: { target?: string } } } | null)?.error : null;
			if (code?.code === "behind_remote") setBehind(code.outcome?.target ?? summary?.branch ?? "");
			haptic("warning");
			setNotice(errorMessage(err, "A ação git falhou."));
			return false;
		} finally {
			setBusy(null);
			void load();
		}
	};

	const confirm = (title: string, text: string, label: string, go: () => void, destructive = false) =>
		Alert.alert(title, text, [
			{ text: "Cancelar", style: "cancel" },
			{ text: label, style: destructive ? "destructive" : "default", onPress: go },
		]);

	if (!summary) {
		return (
			<SheetScroll header={<SheetHeader title={params.title || "Mudanças"} onClose={() => router.back()} />} contentStyle={styles.content}>
				{error ? <Text style={styles.error}>{error}</Text> : <Loading />}
			</SheetScroll>
		);
	}

	// A push the remote turned down counts as behind until the next one works.
	const effective: DeliverySummary =
		behind !== null && !summary.pushFailure?.canSync
			? { ...summary, pushFailure: { classification: "behind", target: behind || null, canSync: true } }
			: summary;
	// Not known yet counts as others waiting: merging must not complete them away.
	const othersSettled =
		projects !== null && projectsSettled(projects.filter((project) => project.workspaceId !== workspaceId).map((project) => reads[project.workspaceId]));
	const stage = stageAmongProjects(deliveryStage(effective, forge), projects === null || othersSettled);
	const project = projects?.find((project) => project.workspaceId === workspaceId) ?? null;
	/** Where the task's conversation runs: its first project. */
	const conversationOf = projects?.[0]?.workspaceId ?? String(params.id);
	// Whether a PR exists decides these two: wait for the forge before offering one.
	const readingForge = forgeLoading && !forge && (stage.kind === "pr" || stage.kind === "clean");
	const pr = forge?.pullRequest ?? null;
	const all = workspaceDiffStat(summary);
	const baseName = summary.baseBranch || pr?.baseBranch || "base";
	const target = `origin/${summary.branch ?? ""}`;
	const conflicts = stage.kind === "conflicts";
	const editedMessage = message.trim() && message.trim() !== summary.commitMessage ? message.trim() : undefined;
	const commitPayload = (push: boolean) => ({
		changesToken: summary.changesToken,
		push,
		...(editedMessage ? { message: editedMessage } : {}),
		...(body?.trim() ? { body: body.trim() } : {}),
	});

	/** The task's conversation: the one this sheet came from, else its latest. */
	const sessionOfTask = async (): Promise<string | null> => {
		if (params.session) return String(params.session);
		const rows = await backend.request<SessionSearchResult[]>("GET", "/api/v1/sessions/search?limit=120");
		const mine = rows.filter((row) => row.workspaceId === conversationOf && !row.archivedAt);
		mine.sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
		return mine[0]?.sessionId ?? null;
	};

	/** Failing checks go to the task's agent: queued behind a running turn, else a turn of their own. */
	const askAgent = async () => {
		setBusy("fix-with-agent");
		setNotice(null);
		try {
			const sessionId = await sessionOfTask();
			if (!sessionId) throw new Error("Não achei a conversa desta tarefa.");
			const prompt = fixChecksPrompt(summary, forge, project && workspaceId !== conversationOf ? { name: project.name, path: project.rootPath } : null);
			try {
				await backend.request("POST", queuePath(sessionId), { sessionId, prompt });
			} catch (err) {
				if (!(err instanceof ApiError && err.status === 400 && /queued while|no active turn/i.test(err.message))) throw err;
				await backend.request("POST", `/api/v1/sessions/${encodeURIComponent(sessionId)}/turns`, { sessionId, prompt });
			}
			haptic("success");
			// Back to the conversation, where the agent picks it up.
			if (params.origin === "thread") router.back();
			else router.replace({ pathname: "/thread/[id]", params: { id: sessionId } });
		} catch (err) {
			haptic("warning");
			setNotice(errorMessage(err, "Não deu para pedir a correção ao agente."));
		} finally {
			setBusy(null);
		}
	};

	/** "Mesclar": the PR is merged, then the task is completed, as on the desktop: with every project merged. */
	const merge = async () => {
		if (!(await run("merge", "merge", undefined, "PR mesclado."))) return;
		if (!othersSettled) return;
		const done = await run("complete", "complete");
		if (done) router.back();
	};

	/** "Atualizar com a base": the desktop merges the base into the task's branch. */
	const updateFromBase = async () => {
		const ok = await run("sync-base", "sync-base", {});
		if (!ok) return;
		const out = (last.current ?? {}) as { updated?: boolean; conflictCount?: number };
		if ((out.conflictCount ?? 0) > 0) {
			haptic("warning");
			setNotice(`A ${baseName} entrou com ${out.conflictCount} conflito(s): resolva no computador.`);
		} else {
			setNotice(out.updated === false ? `Já está em dia com a ${baseName}.` : `Atualizado com a ${baseName}.`);
		}
	};

	const press = (id: StageActionId) => {
		haptic("tap");
		switch (id) {
			case "commit":
				return void run("commit", "commit", commitPayload(false), t("composer.executionDock.actions.committed"));
			case "commit-and-push":
				return confirm("Commitar e enviar?", `O commit vai para ${target}.`, "Enviar", () =>
					void run("commit-and-push", "commit", commitPayload(true), t("composer.executionDock.actions.committedAndPushed")),
				);
			case "push":
				return confirm("Enviar?", `${summary.aheadOfRemoteCount} commit(s) vão para ${target}.`, "Enviar", () =>
					void run("push", "push", undefined, t("composer.executionDock.actions.pushed")),
				);
			case "sync-and-push":
				return confirm(t("composer.executionDock.actions.syncAndPush"), t("composer.executionDock.actions.pushBehindRemoteHint"), "Atualizar e enviar", () =>
					void run("sync-and-push", "sync-and-push", undefined, t("composer.executionDock.actions.syncAndPushSuccess", { target: behind || target })),
				);
			case "create-pr":
				return void run(
					"create-pr",
					"request",
					{ title: prTitle.trim() || null, body: prBody.trim() || null, draft, includeLocalChanges: false, changesToken: summary.changesToken },
					t("composer.executionDock.createRequest.created", { requestLabel: "PR" }),
				);
			case "fix-with-agent":
				return void askAgent();
			case "open-pr":
				if (pr?.url) void Linking.openURL(pr.url);
				return;
			case "merge":
				return confirm(
					`Mesclar o PR${pr?.number ? ` #${pr.number}` : ""}?`,
					`Ele entra na ${baseName} pelo método padrão do repositório${othersSettled ? " e a tarefa é concluída" : ""}. Não dá para desfazer daqui.`,
					"Mesclar",
					() => void merge(),
				);
			case "sync-base":
				return confirm(
					`Atualizar com a ${baseName}?`,
					`O que entrou na ${baseName} é trazido para ${summary.branch ?? "a branch da tarefa"}. Se der conflito, a resolução fica no computador.`,
					"Atualizar",
					() => void updateFromBase(),
				);
			case "complete":
				return confirm("Concluir a tarefa?", 'Ela sai de "Precisa de você" e da lista de ativas, como no computador.', "Concluir", () =>
					void run("complete", "complete").then((ok) => ok && router.back()),
				);
		}
	};

	const label = (id: StageActionId) =>
		id === "merge" ? `Mesclar ${pr?.number ? `PR #${pr.number}` : "PR"}` : stageActionLabel(id, draft);
	const primary = readingForge ? null : stage.primary;
	const secondary = readingForge ? null : stage.secondary;
	const showFooter = primary !== null || secondary !== null;
	const completed = summary.workspaceState === "completed";

	return (
		<View style={styles.root}>
			<SheetScroll
				contentStyle={[styles.content, { paddingBottom: showFooter ? footerHeight : insets.bottom + 16 }]}
				// Inputs stop above the footer, which rides on the keyboard.
				bottomOffset={showFooter ? footerHeight - insets.bottom + 12 : 24}
				header={
					<SheetHeader
						title={params.title || forge?.requestTitle || "Mudanças"}
						onClose={() => router.back()}
						detail={
							<Mono style={styles.route} numberOfLines={1}>
								{summary.branch ?? "HEAD destacado"} → {baseName}
								{all.files > 0 ? (
									<>
										{" · "}
										<Text style={{ color: color.accent }}>+{all.additions}</Text> <Text style={{ color: color.danger }}>−{all.deletions}</Text>
									</>
								) : null}
							</Mono>
						}
					/>
				}
			>
				{projects && projects.length > 1 ? (
					<ProjectList projects={projects} reads={reads} shown={workspaceId} disabled={busy !== null} onShow={onShow} />
				) : null}
				<DeliveryTrail steps={stage.trail} />

				{notice ? (
					<Pressable onPress={() => setNotice(null)} accessibilityRole="button" accessibilityHint="Toque para fechar o aviso">
						<Panel>
							<Text style={styles.body}>{notice}</Text>
						</Panel>
					</Pressable>
				) : null}
				{error ? <Text style={styles.error}>{error}</Text> : null}

				<StageCard
					tone={readingForge ? "wait" : stage.tone}
					eyebrow={readingForge ? "LENDO O GITHUB" : stage.eyebrow}
					headline={readingForge ? "Conferindo se já há um PR…" : stage.headline}
					note={readingForge ? null : stage.note}
				>
					{stage.kind === "commit" ? <CommitFields message={message} onMessage={setMessage} body={body} onBody={setBody} /> : null}
					{stage.kind === "pr" && !readingForge ? (
						<PullRequestFields draft={draft} onDraft={setDraft} title={prTitle} onTitle={setPrTitle} body={prBody} onBody={setPrBody} />
					) : null}
					{pr && stage.kind !== "commit" && stage.kind !== "push" && stage.kind !== "pr" ? <PullRequestLink pr={pr} /> : null}
					{stage.kind === "fix" ? <FailedChecks jobs={forge?.pipeline?.failedJobs ?? []} /> : null}
				</StageCard>

				<FileList workspaceId={workspaceId} local={summary.changes} committed={summary.branchChanges} baseBranch={baseName} />
				{summary.stagedCount > 0 && summary.changes.some((c) => !c.staged) ? (
					<Text style={styles.muted}>Só os arquivos já preparados (staged) entram no commit, como no computador.</Text>
				) : null}

				<MoreActions
					disabled={busy !== null}
					actions={[
						conflicts || stage.kind === "merged"
							? null
							: { key: "sync-base", label: `Atualizar com a ${baseName}`, icon: "refresh-cw", busy: busy === "sync-base", onPress: () => press("sync-base") },
						completed || stage.primary === "complete"
							? null
							: { key: "complete", label: "Concluir", icon: "check", busy: busy === "complete", onPress: () => press("complete") },
						{
							key: "archive",
							label: "Arquivar",
							danger: true,
							busy: busy === "archive",
							onPress: () =>
								confirm(
									"Arquivar a tarefa?",
									"O workspace fica arquivado no computador. Mudanças não enviadas continuam na pasta.",
									"Arquivar",
									() => void run("archive", "archive").then((ok) => ok && router.dismissTo("/")),
									true,
								),
						},
					]}
				/>
			</SheetScroll>

			{showFooter ? (
				// Rides on the keyboard, so the step's button stays in reach while typing.
				<KeyboardStickyView
					offset={{ opened: insets.bottom }}
					style={[styles.footer, { paddingBottom: insets.bottom + 10 }]}
					onLayout={(e) => setFooterHeight(e.nativeEvent.layout.height)}
				>
					{secondary ? (
						<Button label={label(secondary)} variant="ghost" style={{ flex: 1 }} busy={busy === secondary} disabled={busy !== null} onPress={() => press(secondary)} />
					) : null}
					{primary ? (
						<Button
							label={label(primary)}
							style={{ flex: secondary ? 1.6 : 1 }}
							busy={busy === primary}
							disabled={busy !== null || (primary === "open-pr" && !pr?.url)}
							onPress={() => press(primary)}
						/>
					) : null}
				</KeyboardStickyView>
			) : null}
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		root: { flex: 1, backgroundColor: color.bg },
		content: { paddingHorizontal: 16, gap: 16 },
		route: { color: color.mute, fontSize: 12 },
		body: { color: color.fg, fontSize: 14, lineHeight: 20 },
		muted: { color: color.mute, fontSize: 12, lineHeight: 17, paddingHorizontal: 4 },
		error: { color: color.danger, fontSize: 13 },
		footer: {
			position: "absolute",
			left: 0,
			right: 0,
			bottom: 0,
			flexDirection: "row",
			gap: 10,
			paddingHorizontal: 16,
			paddingTop: 12,
			borderTopWidth: StyleSheet.hairlineWidth,
			borderTopColor: color.border,
			backgroundColor: color.bg,
		},
	}),
);
