import {
	accessPolicies,
	agentTurnHeads,
	canSteer,
	catalogOn,
	queuePath,
	queuedTurnPath,
	steerFellBack,
	testWaits,
	steerPath,
	applyFileMention,
	createThreadState,
	findActiveFileMention,
	groupMessages,
	isAccessPolicy,
	isConversation,
	isThreadRunning,
	normalizeProvider,
	pickAccessPolicy,
	proposalsForSession,
	threadApprovalPolicy,
	t,
	stoppedByUsageLimit,
	threadTitle,
	workspaceDiffStat,
	type AccessPolicy,
	type DeliverySummary,
	type FollowUp,
	type QueuedTurn,
	type MobileCatalog,
	type RenderItem,
	type SessionSearchResult,
} from "@dcc/mobile-core";
import { useAgentRequests } from "@/backend/agentRequests";
import { useTaskProposals } from "@/backend/taskProposals";
import { loadProjectAccess, saveProjectAccess } from "@/backend/accessStore";
import { markWorkspaceSeen } from "@/backend/seenResults";
import { cachedCatalog, fetchCatalog } from "@/backend/catalogCache";
import { useBackend, useComputers } from "@/backend/session";
import { ApiError, errorMessage, isAlreadyResolved } from "@/backend/types";
import { ConversationSheet, type ConversationStep } from "@/screens/conversation/ConversationSheet";
import { ProjectOffer } from "@/screens/conversation/ProjectOffer";
import { useConversation } from "@/screens/conversation/useConversation";
import { AssistantBlock, BecameProjectRow, PermissionCard, QuestionCard, SystemRow, TraceBlock, UserBubble } from "@/screens/ThreadParts";
import { ThreadSync, type ThreadSnapshot } from "@/screens/threadSync";
import { useMachineReach } from "@/screens/threadMachine";
import { alpha, makeStyles, useTheme } from "@/theme";
import { AgentRequestCard } from "@/ui/AgentRequestCard";
import { TaskProposalCard } from "@/ui/TaskProposalCard";
import { TestRunCard } from "@/ui/tests/TestRunCard";
import { ConnectionBanner } from "@/ui/ConnectionBanner";
import { AwayLine, ConversationAway } from "@/ui/DesktopAway";
import { AttachmentTray, DictationStatus, MicButton, useAttachments } from "@/ui/ComposerTools";
import { FollowUpToggle, QueueTray } from "@/ui/FollowUp";
import { ModelPill, ModelSheet, type ModelPick } from "@/ui/ModelSheet";
import { MoreButton } from "@/ui/MoreSheet";
import { FileMentionList } from "@/ui/FileMentionList";
import { useDictation } from "@/dictation/useDictation";
import { Glass, GlassButton, GlassPill } from "@/ui/glass";
import { haptic } from "@/ui/haptics";
import { isAway } from "@/ui/MachineAway";
import { Button, Loading, Mono, StateDot } from "@/ui/primitives";
import { EdgeFade } from "@/ui/surfaces";
import { AgentMascot } from "@/ui/sprites";
import Feather from "@expo/vector-icons/Feather";
import { router, useLocalSearchParams } from "expo-router";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
	ActivityIndicator,
	AppState,
	FlatList,
	Pressable,
	StyleSheet,
	Text,
	TextInput,
	View,
	type NativeScrollEvent,
	type NativeSyntheticEvent,
} from "react-native";
import { KeyboardAvoidingView, useKeyboardState } from "react-native-keyboard-controller";
import { useSafeAreaInsets } from "react-native-safe-area-context";

/** The model and effort picked per conversation on this phone, for its next messages. */
const threadPicks = new Map<string, ModelPick>();

export default function ThreadScreen() {
	const { color } = useTheme();
	const styles = useStyles();
	const { id } = useLocalSearchParams<{ id: string }>();
	const threadId = String(id);
	const backend = useBackend();
	const insets = useSafeAreaInsets();
	const [snapshot, setSnapshot] = useState<ThreadSnapshot>({
		state: createThreadState(),
		questions: [],
		loading: true,
		error: null,
		lastSynced: null,
	});
	const [meta, setMeta] = useState<SessionSearchResult | null>(null);
	const [composer, setComposer] = useState("");
	const [sending, setSending] = useState(false);
	const [stopping, setStopping] = useState(false);
	const [resuming, setResuming] = useState(false);
	const [busy, setBusy] = useState<Set<string>>(() => new Set());
	const [notice, setNotice] = useState<string | null>(null);
	const [catalog, setCatalog] = useState<MobileCatalog | null>(() => cachedCatalog(backend));
	/** Picked here; until then the session keeps the level of its latest turn. */
	const [chosenAccess, setChosenAccess] = useState<AccessPolicy | null>(null);
	const [rememberedAccess, setRememberedAccess] = useState<AccessPolicy | null>(null);
	const [selection, setSelection] = useState({ start: 0, end: 0 });
	const [forcedSelection, setForcedSelection] = useState<{ start: number; end: number } | undefined>();
	const [composerFocused, setComposerFocused] = useState(false);
	/** Height of the floating composer, so the list ends above it. */
	const [dockHeight, setDockHeight] = useState(120);
	const [diff, setDiff] = useState<ReturnType<typeof workspaceDiffStat> | null>(null);
	/** While a turn runs: wait for it ("Depois") or steer it ("Agora"). */
	const [followUp, setFollowUp] = useState<FollowUp>("queue");
	const [removing, setRemoving] = useState<Set<string>>(() => new Set());
	const [modelOpen, setModelOpen] = useState(false);
	const [modelPick, setModelPick] = useState<ModelPick | null>(() => threadPicks.get(threadId) ?? null);
	// A task on a paired machine: its files go there, where its agent reads them.
	const attachments = useAttachments(backend, meta?.machineId ?? null);
	const dictation = useDictation(composer, setComposer);
	const input = useRef<TextInput>(null);
	const sync = useRef<ThreadSync | null>(null);
	const list = useRef<FlatList<RenderItem>>(null);
	const stick = useRef(true);
	const listSize = useRef({ content: 0, visible: 0 });

	useEffect(() => {
		const controller = new ThreadSync(backend, threadId, setSnapshot);
		sync.current = controller;
		controller.start();
		const appState = AppState.addEventListener("change", (state) => {
			if (state === "active") controller.nudge();
		});
		return () => {
			appState.remove();
			controller.stop();
			sync.current = null;
		};
	}, [backend, threadId]);

	// No per-session metadata endpoint: find the row in the index; again when
	// its machine comes and goes.
	const metaRead = useRef(0);
	const readMeta = useCallback(() => {
		const read = ++metaRead.current;
		backend
			.request<SessionSearchResult[]>("GET", "/api/v1/sessions/search?limit=120")
			.then((rows) => {
				if (read !== metaRead.current) return;
				const found = rows.find((row) => row.sessionId === threadId);
				if (found) setMeta(found);
			})
			.catch(() => {});
	}, [backend, threadId]);
	useEffect(() => {
		readMeta();
		return () => {
			metaRead.current += 1;
		};
	}, [readMeta]);
	useMachineReach(backend, meta?.machineId, readMeta);

	// What the agent enforces (`capabilities.approvalPolicies`) comes with the catalog.
	useEffect(() => {
		let cancelled = false;
		fetchCatalog(backend)
			.then((next) => {
				if (!cancelled) setCatalog(next);
			})
			.catch(() => {});
		return () => {
			cancelled = true;
		};
	}, [backend]);

	// Opening the thread reads the task's latest result ("Resultado novo" goes away).
	const seenWorkspace = meta?.workspaceId ?? null;
	const finished = !isThreadRunning(snapshot.state) && !snapshot.loading;
	useEffect(() => {
		if (seenWorkspace && finished) markWorkspaceSeen(seenWorkspace);
	}, [seenWorkspace, finished]);

	// The diff chip: what the workspace changed, read on open and again when a turn starts or ends.
	// A conversation without a project has no changes to deliver.
	const conversation = isConversation(meta?.projectId);
	const diffWorkspace = conversation ? null : (meta?.workspaceId ?? null);
	const turnRunning = isThreadRunning(snapshot.state);
	useEffect(() => {
		if (!diffWorkspace) return;
		let cancelled = false;
		backend
			.request<DeliverySummary>("GET", `/api/v1/mobile/workspaces/${encodeURIComponent(diffWorkspace)}/delivery`)
			.then((summary) => {
				if (!cancelled) setDiff(workspaceDiffStat(summary));
			})
			.catch(() => {});
		return () => {
			cancelled = true;
		};
	}, [backend, diffWorkspace, turnRunning]);

	const projectKey = meta?.projectId ?? null;
	useEffect(() => {
		let cancelled = false;
		if (!projectKey) return;
		void loadProjectAccess(projectKey).then((policy) => {
			if (!cancelled) setRememberedAccess(policy);
		});
		return () => {
			cancelled = true;
		};
	}, [projectKey]);

	const agentRequests = useAgentRequests();
	const threadRequests = useMemo(
		() => agentRequests.requests.filter((request) => request.sessionId === threadId),
		[agentRequests.requests, threadId],
	);
	const taskProposals = useTaskProposals();
	const threadProposals = useMemo(
		() => proposalsForSession(taskProposals.proposals, threadId),
		[taskProposals.proposals, threadId],
	);
	const { state, questions } = snapshot;
	// A test that waits for the person goes to the end, with the other
	// requests: the agent's steps since it began would push it out of sight.
	const tests = useMemo(() => state.messages.flatMap((m) => (m.kind === "test" ? [m] : [])), [state.messages]);
	const lastTest = tests.at(-1);
	const waitingTest = lastTest && testWaits(lastTest.run.phase) ? lastTest : null;
	const items = useMemo(
		() => groupMessages(waitingTest ? state.messages.filter((m) => m !== waitingTest) : state.messages),
		[state.messages, waitingTest],
	);
	const running = useMemo(() => isThreadRunning(state), [state]);
	const title = useMemo(() => meta?.threadTitle?.trim() || threadTitle(state.messages) || "Sessão", [meta, state.messages]);
	const waitingOnYou =
		waitingTest !== null ||
		questions.length > 0 ||
		threadRequests.length > 0 ||
		threadProposals.length > 0 ||
		state.messages.some((m) => m.kind === "permission" && !m.resolved);
	const keyboardOpen = useKeyboardState((keyboard) => keyboard.isVisible);
	const heads = useMemo(() => agentTurnHeads(items), [items]);
	// Only the latest turn moves; finished replies stand still, as on the desktop.
	const lastItem = items.at(-1);
	const awaitingFirstOutput =
		running && lastItem?.type === "single" && lastItem.message.kind === "user";
	const liveHead = (running || waitingOnYou) && !awaitingFirstOutput ? heads.at(-1) : undefined;
	const mascotState = waitingOnYou ? "waiting" : "working";
	const agentLabel = meta?.model || (meta?.providerId ? normalizeProvider(meta.providerId) : null);
	// The agent picked here for the next turn, else the session's own.
	const agentId = modelPick?.providerId ?? meta?.providerId;
	// A task on a paired machine runs that machine's agents.
	const placeCatalog = useMemo(() => (catalog ? catalogOn(catalog, meta?.machineId) : null), [catalog, meta?.machineId]);
	const provider = placeCatalog?.providers.find((p) => p.id === agentId) ?? null;
	const availableAccess = useMemo(() => accessPolicies(provider), [provider]);
	const recorded = threadApprovalPolicy(state.messages);
	const sessionAccess = isAccessPolicy(recorded) && availableAccess.includes(recorded) ? recorded : null;
	const access = provider ? pickAccessPolicy(availableAccess, chosenAccess, sessionAccess, rememberedAccess) : null;
	const chooseAccess = (policy: AccessPolicy) => {
		setChosenAccess(policy);
		if (projectKey) saveProjectAccess(projectKey, policy);
	};

	const mention = composerFocused && meta?.workspaceId ? findActiveFileMention(composer, selection.end) : null;
	const insertMention = (path: string) => {
		if (!mention) return;
		const next = applyFileMention(composer, mention, path);
		setComposer(next.text);
		setForcedSelection({ start: next.cursor, end: next.cursor });
		setSelection({ start: next.cursor, end: next.cursor });
		// Tapping the list takes focus away; keep typing where the mention ended.
		input.current?.focus();
	};

	const withBusy = useCallback(async (key: string, run: () => Promise<void>) => {
		setBusy((prev) => new Set(prev).add(key));
		try {
			await run();
		} finally {
			setBusy((prev) => {
				const next = new Set(prev);
				next.delete(key);
				return next;
			});
		}
	}, []);

	const answerFailed = (error: unknown) => {
		if (isAlreadyResolved(error)) setNotice("Esse pedido já tinha sido respondido em outro lugar.");
		else setNotice(errorMessage(error, "Falha ao responder."));
		sync.current?.nudge();
	};

	const respondPermission = (requestId: string, choice: string) =>
		withBusy(requestId, async () => {
			try {
				await backend.request("POST", `/api/v1/sessions/${encodeURIComponent(threadId)}/respond-permission`, {
					sessionId: threadId,
					requestId,
					behavior: choice,
				});
				sync.current?.nudge();
			} catch (error) {
				answerFailed(error);
			}
		});

	const respondQuestion = (requestId: string, answers: Array<{ question: string; answer: string }>) =>
		withBusy(requestId, async () => {
			try {
				await backend.request("POST", `/api/v1/sessions/${encodeURIComponent(threadId)}/respond-user-input`, {
					sessionId: threadId,
					requestId,
					answers,
				});
				sync.current?.nudge();
			} catch (error) {
				answerFailed(error);
			}
		});

	const uploading = attachments.items.some((item) => item.status === "uploading");
	const hasReadyAttachment = attachments.items.some((item) => item.status === "ready");
	const hasText = composer.trim().length > 0 || hasReadyAttachment;
	// Its machine is away: what shows is the last read, and nothing can be sent there.
	const computers = useComputers();
	const onDesktop = !!meta && !meta.machineId;
	const machineAway = isAway(meta?.machineReach) || (onDesktop && !!computers?.homeAway);
	const awayName = meta?.machine ?? (onDesktop ? computers?.home.name : null) ?? "Máquina";
	// The desktop is back: read what was missed, or the conversation at last.
	const wasAway = useRef(false);
	useEffect(() => {
		if (wasAway.current && !machineAway) sync.current?.nudge();
		wasAway.current = machineAway;
	}, [machineAway]);
	const talk = useConversation(backend, conversation ? (meta?.workspaceId ?? null) : null, { running, away: machineAway });
	const [talkStep, setTalkStep] = useState<ConversationStep | null>(null);
	// It became a project, here or at the computer: the thread is now a task of it.
	const became = state.messages.some((m) => m.kind === "system" && m.project !== undefined);
	useEffect(() => {
		if (became) readMeta();
	}, [became, readMeta]);
	const completeTalk = () => {
		setTalkStep(null);
		void talk.complete().then((refused) => {
			if (refused) setNotice(refused);
			else goBack();
		});
	};
	const canSend = hasText && !uploading && !sending && !machineAway;
	const steerable = running && canSteer(provider);
	const steering = steerable && followUp === "steer";
	const imagesUnsupported =
		provider?.capabilities?.vision === false && attachments.items.some((item) => item.kind === "image");
	/** The session's own agent and model until something else is picked here. */
	const shownPick: ModelPick | null =
		modelPick ?? (meta?.providerId ? { providerId: meta.providerId, model: meta.model ?? null, effort: null, fast: false } : null);

	const send = async () => {
		if (!canSend) return;
		// Dictation never sends by itself; sending stops it with what was heard.
		if (dictation.listening) dictation.stop();
		const prompt = attachments.queue.prompt(composer);
		if (!prompt) return;
		setSending(true);
		setNotice(null);
		try {
			// Without a pick here the desktop keeps the session's latest level;
			// a session with none recorded gets the level shown in the pill.
			const approvalPolicy = chosenAccess ?? (sessionAccess ? undefined : (access ?? undefined));
			// Like the desktop's queue, a follow-up keeps the session's model.
			const queued = {
				sessionId: threadId,
				prompt,
				...(approvalPolicy ? { approvalPolicy } : {}),
				...(modelPick?.effort ? { effort: modelPick.effort } : {}),
				...(modelPick?.fast ? { fastMode: true } : {}),
			};
			// Another agent goes with the turn: the desktop switches the session before it, as its composer does.
			const switched = modelPick && modelPick.providerId !== meta?.providerId ? { providerId: modelPick.providerId } : {};
			const turn = { ...queued, ...switched, ...(modelPick?.model ? { model: modelPick.model } : {}) };
			const sendTurn = async () => {
				await backend.request("POST", `/api/v1/sessions/${encodeURIComponent(threadId)}/turns`, turn);
				// The session now runs on the picked agent: the header follows it.
				if (modelPick && "providerId" in switched) {
					setMeta((current) => (current ? { ...current, providerId: modelPick.providerId, model: modelPick.model } : current));
				}
			};
			const enqueue = async () => {
				try {
					await backend.request("POST", queuePath(threadId), queued);
				} catch (error) {
					// The turn ended while this was being written: it goes as a turn.
					if (error instanceof ApiError && error.status === 400 && /queued while|no active turn/i.test(error.message)) {
						await sendTurn();
						return;
					}
					throw error;
				}
			};
			if (!running) {
				await sendTurn();
			} else if (steering) {
				try {
					await backend.request("POST", steerPath(threadId), { prompt });
				} catch (error) {
					if (!steerFellBack(error)) throw error;
					await enqueue();
					setNotice("O turno já estava fechando: a mensagem vai como a próxima.");
				}
			} else {
				await enqueue();
			}
			setComposer("");
			attachments.queue.clear();
			stick.current = true;
			sync.current?.nudge();
		} catch (error) {
			setNotice(errorMessage(error, "Falha ao enviar."));
		} finally {
			setSending(false);
		}
	};

	const removeQueued = async (turn: QueuedTurn) => {
		setRemoving((prev) => new Set(prev).add(turn.id));
		try {
			await backend.request("DELETE", queuedTurnPath(threadId, turn.id));
			sync.current?.nudge();
		} catch (error) {
			setNotice(errorMessage(error, "Não consegui tirar da fila."));
		} finally {
			setRemoving((prev) => {
				const next = new Set(prev);
				next.delete(turn.id);
				return next;
			});
		}
	};

	/** "Continuar" after the plan's usage limit: the desktop sends its fixed continuation. */
	const resumeAfterLimit = async () => {
		if (resuming) return;
		setResuming(true);
		try {
			await backend.request("POST", `/api/v1/sessions/${encodeURIComponent(threadId)}/usage-limit/resume`, {});
			stick.current = true;
			sync.current?.nudge();
		} catch (error) {
			setNotice(errorMessage(error, "Falha ao retomar."));
		} finally {
			setResuming(false);
		}
	};

	const stop = async () => {
		if (stopping) return;
		setStopping(true);
		try {
			await backend.request("POST", `/api/v1/sessions/${encodeURIComponent(threadId)}/abort`, { sessionId: threadId });
			sync.current?.nudge();
		} catch (error) {
			setNotice(errorMessage(error, "Falha ao parar."));
		} finally {
			setStopping(false);
		}
	};

	/**
	 * To the last message, from the sizes the list reported. `scrollToEnd` keeps
	 * the height from before the keyboard shrank the list and stops short.
	 */
	const scrollToBottom = (animated: boolean) => {
		const { content, visible } = listSize.current;
		list.current?.scrollToOffset({ offset: Math.max(0, content - visible), animated });
	};

	const followEnd = () => {
		if (stick.current) requestAnimationFrame(() => scrollToBottom(false));
	};


	// The keyboard shrinks the list once its animation ends; then keep the latest
	// message in view above the composer.
	useEffect(() => {
		if (!keyboardOpen) return;
		stick.current = true;
		const timer = setTimeout(() => scrollToBottom(true), 450);
		return () => clearTimeout(timer);
	}, [keyboardOpen]);

	const onScroll = (event: NativeSyntheticEvent<NativeScrollEvent>) => {
		const { contentOffset, contentSize, layoutMeasurement } = event.nativeEvent;
		stick.current = contentSize.height - contentOffset.y - layoutMeasurement.height < 120;
	};

	const renderItem = ({ item }: { item: RenderItem }) => {
		if (!heads.includes(item.key)) return renderBody(item);
		return (
			<View style={{ gap: 8 }}>
				<AgentHeader meta={meta} label={agentLabel} state={item.key === liveHead ? mascotState : "idle"} />
				{renderBody(item)}
			</View>
		);
	};

	const renderTest = (test: (typeof tests)[number]) => (
		<TestRunCard
			key={test.run.id}
			backend={backend}
			sessionId={threadId}
			run={test.run}
			outdated={test.outdated}
			machine={meta?.machine ?? null}
			latest={test === lastTest}
			running={running}
			onChanged={() => sync.current?.nudge()}
		/>
	);

	const renderBody = (item: RenderItem) => {
		if (item.type === "trace") return <TraceBlock steps={item.steps} />;
		const message = item.message;
		switch (message.kind) {
			case "user":
				return <UserBubble text={message.text} backend={backend} sessionId={threadId} />;
			case "assistant":
				return <AssistantBlock message={message} />;
			case "system":
				return message.project ? <BecameProjectRow text={message.text} project={message.project} /> : <SystemRow text={message.text} />;
			case "test":
				return renderTest(message);
			case "permission":
				return (
					<PermissionCard
						message={message}
						busy={busy.has(message.requestId)}
						onRespond={(choice) => {
							haptic(choice === "deny" ? "warning" : "success");
							void respondPermission(message.requestId, choice);
						}}
					/>
				);
			default:
				return <TraceBlock steps={[message]} />;
		}
	};

	const goBack = () => (router.canGoBack() ? router.back() : router.replace("/"));
	const openDelivery = meta?.workspaceId && !conversation
		? () => router.push({ pathname: "/delivery/[id]", params: { id: meta.workspaceId!, session: threadId, title, origin: "thread" } })
		: undefined;
	const stateText = waitingOnYou ? "precisa de você" : running ? "rodando" : "parado";
	const dockBottom = keyboardOpen ? 8 : Math.max(insets.bottom, 8);
	const headerSpace = insets.top + 6 + 48 + (diff ? 44 : 0) + 6;
	const banner = (
		<View style={{ gap: 8, marginBottom: 8 }}>
			<ConnectionBanner backend={backend} />
			{snapshot.error && !machineAway ? <Text style={styles.error}>{snapshot.error}</Text> : null}
			{notice ? (
				<Pressable onPress={() => setNotice(null)}>
					<Text style={styles.notice}>{notice}</Text>
				</Pressable>
			) : null}
		</View>
	);

	return (
		<KeyboardAvoidingView style={styles.root} behavior="padding">
			{/* Padding shrinks this wrapper, not the floating chrome: absolute children
			    are placed against the inner view, so they rise with the keyboard. */}
			<View style={styles.frame}>
				{onDesktop && machineAway && items.length === 0 ? (
					<View style={{ flex: 1, paddingTop: headerSpace }}>
						<ConversationAway name={awayName} />
					</View>
				) : snapshot.loading && items.length === 0 ? (
					<View style={{ flex: 1, paddingTop: headerSpace }}>
						<Loading />
					</View>
				) : (
					<FlatList
						ref={list}
						data={items}
						keyExtractor={(item) => item.key}
						renderItem={renderItem}
						extraData={`${liveHead}/${mascotState}/${agentLabel}/${running}/${meta?.machine}`}
						contentContainerStyle={[styles.listContent, { paddingTop: headerSpace, paddingBottom: dockHeight + dockBottom + 20 }]}
						scrollIndicatorInsets={{ top: headerSpace - insets.top, bottom: dockHeight }}
						ListHeaderComponent={banner}
						ItemSeparatorComponent={() => <View style={{ height: 12 }} />}
						onScroll={onScroll}
						scrollEventThrottle={64}
						onContentSizeChange={(_, height) => {
							listSize.current.content = height;
							followEnd();
						}}
						// The keyboard closing resizes the list without changing its content.
						onLayout={(event) => {
							listSize.current.visible = event.nativeEvent.layout.height;
							followEnd();
						}}
						keyboardShouldPersistTaps="handled"
						ListFooterComponent={
							awaitingFirstOutput ||
							waitingTest ||
							questions.length > 0 ||
							threadRequests.length > 0 ||
							threadProposals.length > 0 ||
							talk.offered ? (
								<View style={{ gap: 12, marginTop: 12 }}>
									{awaitingFirstOutput ? <AgentHeader meta={meta} label={agentLabel} state={mascotState} /> : null}
									{waitingTest ? renderTest(waitingTest) : null}
									{threadRequests.map((request) => (
										<AgentRequestCard
											key={request.requestId}
											request={request}
											busy={agentRequests.answering.has(request.requestId)}
											onRespond={(answer) =>
												void agentRequests.respond(request, answer).then((text) => {
													if (text) setNotice(text);
													sync.current?.nudge();
												})
											}
										/>
									))}
									{threadProposals.map((proposal) => (
										<TaskProposalCard
											key={proposal.id}
											proposal={proposal}
											busy={taskProposals.answering.has(proposal.id)}
											onAnswer={(action) =>
												void taskProposals.answer(proposal, action).then((text) => {
													if (text) setNotice(text);
													sync.current?.nudge();
												})
											}
										/>
									))}
									{talk.offered && !running ? (
										<ProjectOffer onLater={talk.dismissOffer} onMake={() => setTalkStep("name")} />
									) : null}
									{questions.map((request) => (
										<QuestionCard
											key={request.requestId}
											request={request}
											busy={busy.has(request.requestId)}
											onSubmit={(answers) => {
												haptic("success");
												void respondQuestion(request.requestId, answers);
											}}
										/>
									))}
								</View>
							) : null
						}
					/>
				)}

				<EdgeFade edge="top" height={headerSpace + 16} solid={(headerSpace - 10) / (headerSpace + 16)} />
				<EdgeFade edge="bottom" height={dockHeight + dockBottom + 28} solid={0.45} />

				<View style={[styles.header, { top: insets.top + 6 }]}>
					{/* Opened from a notification on a cold start, the thread is the only screen. */}
					<GlassButton icon="chevron-left" accessibilityLabel="Voltar" onPress={goBack} />
					<View style={styles.titleBlock}>
						<Text style={styles.title} numberOfLines={1} accessibilityRole="header">
							{title}
						</Text>
						{machineAway ? (
							<View style={styles.subtitle}>
								<View style={styles.awayDot} />
								{/* A long name gives way; "fora do ar" never does. */}
								<Mono style={styles.subtitleText} numberOfLines={1}>
									{awayName}
								</Mono>
								<Mono style={[styles.subtitleText, styles.awayWord]}>· fora do ar</Mono>
							</View>
						) : (
							<View style={styles.subtitle}>
								<StateDot state={waitingOnYou ? "wait" : running ? "live" : "idle"} size={6} />
								<Mono style={styles.subtitleText} numberOfLines={1}>
									{[stateText, agentLabel].filter(Boolean).join(" · ")}
								</Mono>
							</View>
						)}
					</View>
					{conversation ? (
						<GlassButton icon="more-horizontal" accessibilityLabel="Mais opções da conversa" onPress={() => setTalkStep("menu")} />
					) : openDelivery ? (
						<GlassButton icon="git-pull-request" accessibilityLabel="Entrega: commit, envio e PR" onPress={openDelivery} />
					) : (
						<View style={{ width: 44 }} />
					)}
				</View>

				{diff ? (
					<View style={[styles.diffRow, { top: insets.top + 60 }]} pointerEvents="box-none">
						<GlassPill
							onPress={openDelivery}
							accessibilityLabel={`${diff.branch ?? "Workspace"}: ${diff.files} arquivos alterados, ${diff.additions} linhas a mais, ${diff.deletions} a menos. Abrir entrega`}
							style={styles.diffPill}
						>
							<Feather name="git-branch" size={12} color={color.mute} />
							{diff.branch ? (
								<Mono style={styles.diffBranch} numberOfLines={1}>
									{diff.branch}
								</Mono>
							) : null}
							<Mono style={styles.diffText}>
								{diff.files === 0 ? "· sem mudanças" : `· ${diff.files} ${diff.files === 1 ? "arquivo" : "arquivos"}`}
							</Mono>
							{diff.files > 0 ? <Mono style={[styles.diffText, { color: color.accent }]}>+{diff.additions}</Mono> : null}
							{diff.files > 0 ? <Mono style={[styles.diffText, { color: color.danger }]}>−{diff.deletions}</Mono> : null}
							<Feather name="chevron-right" size={13} color={color.mute} />
						</GlassPill>
					</View>
				) : null}

				{/* With the keyboard up it already covers the home indicator / nav bar. */}
				<View style={[styles.dock, { bottom: dockBottom }]} onLayout={(event) => setDockHeight(event.nativeEvent.layout.height)}>
						{mention && meta?.workspaceId ? (
							<FileMentionList
								backend={backend}
								scope={{ workspaceId: meta.workspaceId }}
								query={mention.query}
								onPick={insertMention}
							/>
						) : null}
						{!running && stoppedByUsageLimit(state.messages) ? (
							<Button
								label={t("usageLimit.continue")}
								variant="ghost"
								busy={resuming}
								onPress={() => void resumeAfterLimit()}
								accessibilityLabel={t("usageLimit.continue")}
							/>
						) : null}
					<QueueTray queue={state.queue} removing={removing} onRemove={(turn) => void removeQueued(turn)} />
					<Glass radius={26} style={styles.capsule}>
						{machineAway ? (
							<AwayLine name={awayName} />
						) : null}
						<AttachmentTray attachments={attachments} />
						{imagesUnsupported ? <Text style={styles.notice}>{t("composer.attachments.imagesUnsupported")}</Text> : null}
						<DictationStatus dictation={dictation} />
						<TextInput
							ref={input}
							value={composer}
							onChangeText={setComposer}
							selection={forcedSelection}
							onSelectionChange={(event) => {
								setSelection(event.nativeEvent.selection);
								setForcedSelection(undefined);
							}}
							onFocus={() => setComposerFocused(true)}
							onBlur={() => setComposerFocused(false)}
							placeholder={
								running
									? canSteer(provider)
										? "Escreva para orientar ou deixar na fila"
										: "Escreva; sai quando o agente terminar"
									: "Mensagem para o agente"
							}
							placeholderTextColor={color.faint}
							style={styles.input}
							multiline
							// Prompts carry identifiers and commands; autocorrect mangles them.
							autoCorrect={false}
							editable={!sending && !dictation.listening}
							accessibilityLabel="Mensagem para o agente"
						/>
						<View style={styles.composerRow}>
							<MoreButton
								attachments={attachments}
								disabled={sending}
								access={
									provider
										? { available: availableAccess, value: access, onChange: chooseAccess, providerLabel: provider.label }
										: undefined
								}
							/>
							{steerable && hasText ? <FollowUpToggle value={followUp} onChange={setFollowUp} /> : null}
							{!running && shownPick ? (
								<ModelPill
									providers={placeCatalog?.providers ?? []}
									pick={shownPick}
									fallbackLabel={agentLabel}
									showEffort={!!modelPick?.effort}
									disabled={!provider || sending}
									onPress={() => setModelOpen(true)}
								/>
							) : null}
							<View style={{ flex: 1 }} />
							<MicButton dictation={dictation} disabled={sending} />
							{running ? (
								<Pressable
									onPress={() => {
										haptic("warning");
										void stop();
									}}
									style={[styles.roundButton, styles.stopButton]}
									accessibilityRole="button"
									accessibilityLabel="Parar o agente"
								>
									{stopping ? <ActivityIndicator size="small" color={color.danger} /> : <Feather name="square" size={14} color={color.danger} />}
								</Pressable>
							) : null}
							{!running || hasText ? (
								<Pressable
									onPress={() => {
										haptic("tap");
										void send();
									}}
									disabled={!canSend}
									style={[styles.sendButton, steering && { backgroundColor: color.info }, { opacity: canSend ? 1 : 0.4 }]}
									accessibilityRole="button"
									accessibilityLabel={!running ? "Enviar" : steering ? "Orientar o agente agora" : "Pôr na fila"}
								>
									{sending ? (
										<ActivityIndicator size="small" color={steering ? "#ffffff" : color.accentInk} />
									) : (
										<Feather name="arrow-up" size={18} color={steering ? "#ffffff" : color.accentInk} />
									)}
								</Pressable>
							) : null}
						</View>
					</Glass>
					<ModelSheet
						visible={modelOpen}
						providers={placeCatalog?.providers ?? []}
						value={shownPick}
						onChange={(next) => {
							setModelPick(next);
							threadPicks.set(threadId, next);
						}}
						onClose={() => setModelOpen(false)}
					/>
					<ConversationSheet
						step={talkStep}
						running={running}
						folder={talk.folder}
						title={title}
						computer={meta?.machine ?? computers?.home.name ?? "este computador"}
						onStep={setTalkStep}
						onComplete={completeTalk}
						onMake={async (name) => {
							const refused = await talk.makeProject(name);
							if (!refused) {
								sync.current?.nudge();
								readMeta();
							}
							return refused;
						}}
					/>
				</View>
			</View>
		</KeyboardAvoidingView>
	);
}

/** The robot and model label over each agent reply, like the desktop's assistant header. */
function AgentHeader({
	meta,
	label,
	state,
}: {
	meta: SessionSearchResult | null;
	label: string | null;
	state: "idle" | "working" | "waiting";
}) {
	const styles = useStyles();
	return (
		<View style={styles.agentHeader}>
			<AgentMascot provider={meta?.providerId} model={meta?.model} state={state} size={24} />
			{label ? (
				<Mono style={styles.agentLabel} numberOfLines={1}>
					{label}
				</Mono>
			) : null}
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		root: { flex: 1, backgroundColor: color.bg },
		frame: { flex: 1 },
		header: { position: "absolute", left: 16, right: 16, flexDirection: "row", alignItems: "center", gap: 10 },
		titleBlock: { flex: 1, minWidth: 0, alignItems: "center" },
		title: { color: color.fg, fontSize: 16, fontWeight: "600", letterSpacing: -0.2, maxWidth: "100%" },
		subtitle: { flexDirection: "row", alignItems: "center", gap: 6, marginTop: 3, maxWidth: "100%" },
		subtitleText: { fontSize: 11, color: color.mute, flexShrink: 1 },
		diffRow: { position: "absolute", left: 16, right: 16, alignItems: "center" },
		diffPill: { gap: 6, minHeight: 34, paddingHorizontal: 12, maxWidth: "100%" },
		diffBranch: { fontSize: 12, color: color.fg, flexShrink: 1 },
		diffText: { fontSize: 12, color: color.mute },
		error: { color: color.danger, fontSize: 12 },
		notice: { color: color.mute, fontSize: 12 },
		// Its machine is away: a line of its own at the top of the composer, a long name ends in "…".
		awayWord: { flexShrink: 0 },
		awayDot: { width: 7, height: 7, borderRadius: 4, borderWidth: 1.5, borderColor: color.mute },
		listContent: { paddingHorizontal: 16 },
		agentHeader: { flexDirection: "row", alignItems: "center", gap: 8 },
		agentLabel: { fontSize: 11, color: color.mute, flexShrink: 1 },
		dock: { position: "absolute", left: 12, right: 12, gap: 8 },
		capsule: { paddingHorizontal: 8, paddingTop: 6, paddingBottom: 8, gap: 6 },
		composerRow: { flexDirection: "row", alignItems: "center", gap: 6 },
		input: {
			maxHeight: 140,
			minHeight: 40,
			color: color.fg,
			paddingHorizontal: 8,
			paddingTop: 8,
			paddingBottom: 4,
			fontSize: 16,
		},
		roundButton: { width: 36, height: 36, borderRadius: 18, alignItems: "center", justifyContent: "center" },
		sendButton: {
			width: 40,
			height: 40,
			borderRadius: 20,
			backgroundColor: color.accent,
			alignItems: "center",
			justifyContent: "center",
		},
		stopButton: { backgroundColor: alpha(color.danger, 0.14) },
	}),
);
