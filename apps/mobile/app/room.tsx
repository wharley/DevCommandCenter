/**
 * The team's one conversation on the phone, as on the Mac: the person
 * writes to the Coordinator, who passes it on to who knows; with `@Nome`
 * they call a teammate directly. Answers read as flat rows under each
 * agent's mascot, a pass as a quiet system line, a task as its work card;
 * a question waits in the conversation with its answers numbered (a tap
 * answers, the field writes another); an approval is answered right on the
 * field; files, photos and dictation go in as in a task. `?to=Nome` opens
 * with "@Nome " written.
 *
 * The list is inverted (newest first): the room opens at its latest lines
 * with no jump, follows what comes while the person is at the end, and
 * stays put when they scrolled up, where "N novas" takes them back. Each
 * agent at work shows live at the end (`roomLive`), with the turns that
 * stopped and the messages queued. Rows are memoized and a read keeps the
 * objects that did not change, so typing or a read redraws only what moved.
 */
import {
	applyFileMention,
	findActiveFileMention,
	linesSince,
	matchingAgents,
	queuedLabel,
	roomItems,
	coordinatorState,
	isCoordinator,
	roomReasonLabel,
	t,
	type ResidentAgent,
	type RoomApproval,
	type RoomCard,
	type RoomLine,
	type RoomLive,
	type RoomQueued,
	type RoomQueuedTask,
	type RoomQuestion,
	type RoomReaction,
	type RoomStopped,
	type RoomTask,
} from "@dcc/mobile-core";
import { useTeams } from "@/backend/residentAgents";
import { useBackend } from "@/backend/session";
import { sendError, useTeamRoom, type ApprovalChoice } from "@/backend/teamRoom";
import { useDictation } from "@/dictation/useDictation";
import { AgentLine, ApprovalDock, DayPill, MentionList, PersonLine, WorkingLine } from "@/screens/roomParts";
import { JumpPill, LiveRow, QueuedTaskRow, StoppedRow } from "@/screens/roomLive";
import { RoomCardRow } from "@/screens/roomCards";
import { RuleSheet } from "@/screens/roomReactions";
import { QuestionRow, useQuestionAnswer } from "@/screens/roomQuestion";
import { makeStyles, useTheme } from "@/theme";
import { AttachButton, AttachmentTray, DictationStatus, MicButton, useAttachments } from "@/ui/ComposerTools";
import { ConnectionBanner } from "@/ui/ConnectionBanner";
import { AwayLine, ConversationAway } from "@/ui/DesktopAway";
import { Glass, GlassButton } from "@/ui/glass";
import { haptic } from "@/ui/haptics";
import { Loading, Mono } from "@/ui/primitives";
import { ResidentMascot } from "@/ui/ResidentMascot";
import { EdgeFade } from "@/ui/surfaces";
import Feather from "@expo/vector-icons/Feather";
import { router, useIsFocused, useLocalSearchParams } from "expo-router";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
	ActivityIndicator,
	FlatList,
	Linking,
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

/** One row of the room's list, with the air above it. */
type RowBody = { key: string } & (
	| { type: "day"; label: string }
	| { type: "line"; line: RoomLine; first: boolean }
	| { type: "card"; card: RoomCard }
	| { type: "stopped"; stopped: RoomStopped }
	| { type: "live"; live: RoomLive }
	| { type: "working"; agent: ResidentAgent }
	| { type: "question"; question: RoomQuestion }
	| { type: "queued"; queued: RoomQueued }
	| { type: "queuedTask"; task: RoomQueuedTask }
);
type Row = RowBody & { gap: number };

/** Scrolled this far from the end, the conversation stops following. */
const FOLLOW_SLACK = 64;

/**
 * The room's lines in time order with its cards among them: a pill at each
 * new day, an answer within its group close, a new speaker or a card with
 * air; DCC's own cards (a limit, a proposal) after them all.
 */
function lineRows(lines: RoomLine[], cards: RoomCard[]): Row[] {
	return roomItems(lines, new Date(), cards).map((item, index): Row => {
		const gap = index === 0 ? 0 : item.type === "line" && !item.first ? 8 : item.type === "card" ? 14 : 18;
		switch (item.type) {
			case "day":
				return { type: "day", key: item.key, label: item.label, gap };
			case "card":
				return { type: "card", key: item.key, card: item.card, gap };
			case "line":
				return { type: "line", key: item.key, line: item.line, first: item.first, gap };
		}
	});
}

/**
 * After the lines: the stops to try again, the agents at work and the
 * messages queued; then all of it newest first, as the inverted list reads
 * it. The lines' rows are built apart, so a beat of the turns at work keeps them.
 */
function roomRows(
	lines: Row[],
	stopped: RoomStopped[],
	live: RoomLive[],
	working: ResidentAgent[],
	question: RoomQuestion | null,
	queued: RoomQueued[],
	queuedTasks: RoomQueuedTask[],
): Row[] {
	const after: Row[] = [];
	const push = (row: RowBody, gap: number) => after.push({ ...row, gap: lines.length + after.length === 0 ? 0 : gap });
	for (const stop of stopped) push({ type: "stopped", key: `stopped-${stop.sessionId}-${stop.turnId}`, stopped: stop }, 14);
	for (const turn of live) push({ type: "live", key: `live-${turn.key}`, live: turn }, 18);
	for (const task of queuedTasks) push({ type: "queuedTask", key: `queued-task-${task.delegationId}`, task }, 14);
	// An older desktop says only who works: the plain line.
	for (const agent of working) push({ type: "working", key: `working-${agent.id}`, agent }, 18);
	if (question) push({ type: "question", key: `question-${question.requestId}`, question }, 18);
	for (const message of queued) push({ type: "queued", key: `queued-${message.id}`, queued: message }, 14);
	return [...lines, ...after].reverse();
}

/** `on`: the computer the team lives on (none: the desktop). The conversation never changes computers. */
export default function TeamRoomScreen() {
	const { on, to } = useLocalSearchParams<{ on?: string; to?: string }>();
	return <TeamRoom key={on ?? "home"} on={on ?? null} to={to} />;
}

function TeamRoom({ on, to }: { on: string | null; to?: string }) {
	const backend = useBackend();
	const { color } = useTheme();
	const styles = useStyles();
	const insets = useSafeAreaInsets();
	const { computers, team } = useTeams();
	const { agents } = team(on);
	const computer = computers.find((one) => one.id === on);
	/** Gone from this phone's computers reads as away, too. */
	const away = computer?.away ?? true;
	const computerName = computer?.name ?? "Máquina";
	const coordinator = agents.find(isCoordinator) ?? null;
	const focused = useIsFocused();
	const room = useTeamRoom(backend, on, computer?.online ?? false, focused);
	const [text, setText] = useState(to ? `@${to} ` : "");
	const [selection, setSelection] = useState({ start: text.length, end: text.length });
	const [forced, setForced] = useState<{ start: number; end: number } | undefined>(undefined);
	const [sending, setSending] = useState(false);
	const [notice, setNotice] = useState<{ text: string; error: boolean } | null>(null);
	const [dockHeight, setDockHeight] = useState(120);
	const attachments = useAttachments(backend, on);
	const dictation = useDictation(text, setText);
	const input = useRef<TextInput>(null);
	const list = useRef<FlatList<Row>>(null);
	const [scrolledUp, setScrolledUp] = useState(false);
	const up = useRef(false);
	const [seen, setSeen] = useState<string | null>(null);
	const keyboardOpen = useKeyboardState((keyboard) => keyboard.isVisible);

	const byId = useMemo(() => new Map(agents.map((agent) => [agent.id, agent])), [agents]);
	const mention = findActiveFileMention(text, selection.end);
	const matches = mention ? matchingAgents(agents, mention.query) : [];
	// Who works in the conversation; an older desktop only says how each agent is anywhere.
	const working = useMemo(
		() => (room.working ? agents.filter((agent) => room.working!.includes(agent.id)) : agents.filter((agent) => agent.state === "working")),
		[agents, room.working],
	);
	const { reply: replyTo } = room;
	const reply = useCallback(
		(question: RoomQuestion, answers: Array<{ question: string; answer: string }>) => {
			void replyTo(question, answers).then((failed) => failed && setNotice({ text: failed, error: true }));
		},
		[replyTo],
	);
	const asked = useQuestionAnswer(room.questions, reply);
	const lined = useMemo(() => lineRows(room.lines, room.cards), [room.lines, room.cards]);
	const rows = useMemo(() => {
		const atWork = new Set(room.live.map((turn) => turn.agentId));
		return roomRows(
			lined,
			room.stopped.filter((stop) => byId.has(stop.agentId)),
			room.live.filter((turn) => byId.has(turn.agentId)),
			working.filter((agent) => !atWork.has(agent.id)),
			asked.question,
			room.queued,
			room.queuedTasks.filter((task) => byId.has(task.agentId)),
		);
	}, [lined, room.stopped, room.live, room.queued, room.queuedTasks, working, byId, asked.question]);

	// At the end the newest line is seen; scrolled up, what comes is counted.
	const newest = room.lines.at(-1)?.key ?? null;
	useEffect(() => {
		if (!scrolledUp) setSeen(newest);
	}, [newest, scrolledUp]);
	const unseen = scrolledUp ? linesSince(room.lines, seen) : 0;

	const onScroll = useCallback((event: NativeSyntheticEvent<NativeScrollEvent>) => {
		// Inverted: the end of the room is offset 0.
		const away = event.nativeEvent.contentOffset.y > FOLLOW_SLACK;
		if (away !== up.current) {
			up.current = away;
			setScrolledUp(away);
		}
	}, []);
	const toEnd = useCallback(() => list.current?.scrollToOffset({ offset: 0, animated: true }), []);

	const address = (agent: ResidentAgent) => {
		if (!mention) return;
		const next = applyFileMention(text, mention, agent.name);
		setText(next.text);
		setForced({ start: next.cursor, end: next.cursor });
		// The pick keeps the person writing.
		input.current?.focus();
	};

	/** The `@` button: starts a mention where the person writes. */
	const startMention = () => {
		haptic("tap");
		const at = selection.end;
		const glued = at > 0 && !/\s/.test(text[at - 1] ?? "");
		const insert = glued ? " @" : "@";
		const next = text.slice(0, at) + insert + text.slice(at);
		setText(next);
		setSelection({ start: at + insert.length, end: at + insert.length });
		setForced({ start: at + insert.length, end: at + insert.length });
		input.current?.focus();
	};

	const uploading = attachments.items.some((item) => item.status === "uploading");
	const hasReady = attachments.items.some((item) => item.status === "ready");
	const canSend = (text.trim().length > 0 || hasReady) && !uploading && !sending && !away;

	const send = async () => {
		if (!canSend) return;
		if (dictation.listening) dictation.stop();
		// A question waiting: what is written answers it.
		if (asked.part && text.trim()) {
			haptic("success");
			asked.give(text.trim());
			setText("");
			toEnd();
			return;
		}
		const message = attachments.queue.prompt(text);
		if (!message) return;
		setSending(true);
		setNotice(null);
		try {
			const sent = await room.send(message);
			haptic("success");
			setText("");
			attachments.queue.clear();
			toEnd();
			setNotice({
				text: sent.queued ? queuedLabel(sent.agentName) : `Foi para ${sent.agentName} · ${roomReasonLabel(sent.reason)}`,
				error: false,
			});
		} catch (error) {
			haptic("warning");
			setNotice({ text: sendError(error), error: true });
		} finally {
			setSending(false);
		}
	};

	const answer = (approval: RoomApproval, choice: ApprovalChoice, reason?: string) => {
		haptic(choice === "deny" ? "warning" : "success");
		void room.answer(approval, choice, reason).then((failed) => failed && setNotice({ text: failed, error: true }));
	};

	// Stable, so a row redraws only when its own line moves.
	const { retry, stop, handoff, steps: loadSteps, react, answerProposal, continueLimit, answerReply, keepRule } = room;
	/** The answer whose 👎 asks "Guardar como regra?". */
	const [rule, setRule] = useState<{ agentId: string } | null>(null);
	const failed = useCallback((text: string | null) => {
		if (text) setNotice({ text, error: true });
	}, []);
	const openLine = useCallback((line: RoomLine) => router.push({ pathname: "/thread/[id]", params: { id: line.sessionId } }), []);
	const openTask = useCallback(
		(task: RoomTask, where: "thread" | "delivery") =>
			where === "thread" && task.sessionId
				? router.push({ pathname: "/thread/[id]", params: { id: task.sessionId } })
				: router.push({ pathname: "/delivery/[id]", params: { id: task.workspaceId, ...(task.sessionId ? { session: task.sessionId } : {}) } }),
		[],
	);
	const openLive = useCallback(
		(turn: RoomLive) =>
			turn.kind === "task" && turn.task?.workspaceId && !turn.sessionId
				? router.push({ pathname: "/delivery/[id]", params: { id: turn.task.workspaceId } })
				: router.push({ pathname: "/thread/[id]", params: { id: turn.sessionId } }),
		[],
	);
	const onHandoff = useCallback(
		(line: RoomLine, action: "pass" | "ignore") => {
			void handoff(line, action).then(failed);
			if (action === "pass") toEnd();
		},
		[handoff, failed, toEnd],
	);
	const onStop = useCallback((turn: RoomLive) => void stop(turn).then(failed), [stop, failed]);
	const onReact = useCallback(
		(line: RoomLine, reaction: RoomReaction | null) => {
			void react(line, reaction).then((error) => {
				failed(error);
				if (!error && reaction === "down") setRule({ agentId: line.agentId });
			});
		},
		[react, failed],
	);
	const onKeepRule = (body: string) => {
		if (!rule) return;
		void keepRule(rule.agentId, body).then((error) => {
			if (error) {
				setNotice({ text: error, error: true });
				return;
			}
			setRule(null);
			setNotice({ text: t("agents.reactions.kept"), error: false });
		});
	};
	const openCard = useCallback((card: RoomCard, where: "thread" | "delivery") => {
		if (where === "delivery" && card.workspaceId) {
			router.push({ pathname: "/delivery/[id]", params: { id: card.workspaceId, ...(card.sessionId ? { session: card.sessionId } : {}) } });
		} else if (card.sessionId) {
			router.push({ pathname: "/thread/[id]", params: { id: card.sessionId } });
		} else if (card.workspaceId) {
			router.push({ pathname: "/delivery/[id]", params: { id: card.workspaceId } });
		} else if (card.checkIn?.url) {
			void Linking.openURL(card.checkIn.url);
		}
	}, []);
	const actOnCard = useCallback(
		(card: RoomCard, action: "create" | "discard" | "continue" | "send") => {
			const answered =
				card.kind === "replyProposal"
					? answerReply(card, action === "send" ? "send" : "discard")
					: action === "continue"
						? continueLimit(card)
						: answerProposal(card, action === "send" ? "create" : action);
			void answered.then(failed);
		},
		[answerProposal, answerReply, continueLimit, failed],
	);
	const onRetry = useCallback(
		(turn: RoomStopped) => {
			void retry(turn).then(failed);
			toEnd();
		},
		[retry, failed, toEnd],
	);

	const goBack = () => (router.canGoBack() ? router.back() : router.replace("/"));
	const headerSpace = insets.top + 6 + 48 + 6;
	const dockBottom = keyboardOpen ? 8 : Math.max(insets.bottom, 8);
	const asking = room.approvals.length > 0 || room.questions.length > 0;
	// "Frontend trabalhando · QA pergunta", or what the Coordinator is for.
	const busyNames = [...new Set([...room.live.map((turn) => byId.get(turn.agentId)?.name), ...working.map((agent) => agent.name)])].filter(
		(name): name is string => !!name,
	);
	const askingNames = [...new Set([...room.questions.map((question) => question.agentName), ...room.approvals.map((approval) => approval.agentName)])].filter(Boolean);
	const doing = [...busyNames.map((name) => `${name} trabalhando`), ...askingNames.map((name) => `${name} pergunta`)].join(" · ");

	const answering = room.answering;
	const renderItem = useCallback(
		({ item }: { item: Row }) => {
			const row = (() => {
				switch (item.type) {
					case "day":
						return <DayPill label={item.label} />;
					case "line": {
						const agent = byId.get(item.line.agentId);
						if (item.line.speaker === "person") return <PersonLine line={item.line} agent={agent} team={agents} />;
						if (!agent) return null;
						return (
							<AgentLine
								line={item.line}
								agent={agent}
								first={item.first}
								handing={answering.has(`handoff:${item.line.key}`)}
								onOpen={openLine}
								onTask={openTask}
								onHandoff={onHandoff}
								loadSteps={loadSteps}
								onReact={onReact}
								team={agents}
							/>
						);
					}
					case "card": {
						const agent = item.card.agentId ? byId.get(item.card.agentId) : undefined;
						// A card of an agent the phone does not know yet waits for the team's next read.
						if (item.card.agentId && !agent) return null;
						return <RoomCardRow card={item.card} agent={agent} busy={answering.has(`card:${item.card.key}`)} onOpen={openCard} onAct={actOnCard} />;
					}
					case "stopped": {
						const agent = byId.get(item.stopped.agentId);
						return agent ? (
							<StoppedRow stopped={item.stopped} agent={agent} busy={answering.has(`retry:${item.stopped.turnId}`)} onRetry={onRetry} />
						) : null;
					}
					case "live": {
						const agent = byId.get(item.live.agentId);
						return agent ? (
							<LiveRow live={item.live} agent={agent} stopping={answering.has(`stop:${item.live.sessionId}`)} onStop={onStop} onOpen={openLive} />
						) : null;
					}
					case "queuedTask": {
						const agent = byId.get(item.task.agentId);
						return agent ? <QueuedTaskRow task={item.task} agent={agent} /> : null;
					}
					case "working":
						return <WorkingLine agent={item.agent} />;
					case "question":
						return (
							<QuestionRow
								question={item.question}
								agent={byId.get(item.question.agentId)}
								step={asked.step}
								more={room.questions.length - 1}
								busy={answering.has(item.question.requestId)}
								onPick={asked.give}
							/>
						);
					case "queued": {
						const agent = byId.get(item.queued.agentId);
						return (
							<PersonLine line={{ text: item.queued.text, wake: null }} agent={agent} team={agents} note={queuedLabel(agent?.name ?? "agente")} />
						);
					}
				}
			})();
			return row ? <View style={item.gap ? { paddingTop: item.gap } : undefined}>{row}</View> : null;
		},
		[byId, agents, answering, openLine, openTask, onHandoff, loadSteps, onReact, openCard, actOnCard, onRetry, onStop, openLive, asked, room.questions.length],
	);

	return (
		<KeyboardAvoidingView style={styles.root} behavior="padding">
			<View style={styles.frame}>
				{away && rows.length === 0 ? (
					<View style={{ flex: 1, paddingTop: headerSpace }}>
						<ConversationAway name={computerName} />
					</View>
				) : room.loading && rows.length === 0 ? (
					<View style={{ flex: 1, paddingTop: headerSpace }}>
						<Loading />
					</View>
				) : rows.length === 0 ? (
					<View style={[styles.listContent, { flex: 1, paddingTop: headerSpace }]}>
						<View style={{ marginBottom: 8 }}>
							<ConnectionBanner backend={backend} />
						</View>
						<Text style={styles.empty}>
							Ninguém falou ainda. Peça algo ao Coordenador: ele passa para quem sabe. Com @ você chama alguém direto.
						</Text>
					</View>
				) : (
					<FlatList
						ref={list}
						inverted
						data={rows}
						keyExtractor={(item) => item.key}
						renderItem={renderItem}
						contentContainerStyle={[styles.listContent, { paddingBottom: headerSpace }]}
						// Inverted, the header is the list's end: the room's last line
						// stays above the field on every platform (Android's inverted
						// list does not keep a content padding at the bottom).
						ListHeaderComponent={<View style={{ height: dockHeight + dockBottom + 20 }} />}
						keyboardShouldPersistTaps="handled"
						onScroll={onScroll}
						scrollEventThrottle={64}
						// Scrolled up, what comes in does not move what is being read.
						maintainVisibleContentPosition={scrolledUp ? { minIndexForVisible: 0 } : undefined}
						initialNumToRender={14}
						windowSize={9}
						ListFooterComponent={
							<View style={{ marginBottom: 8 }}>
								<ConnectionBanner backend={backend} />
							</View>
						}
					/>
				)}

				<EdgeFade edge="top" height={headerSpace + 16} solid={(headerSpace - 10) / (headerSpace + 16)} />
				<EdgeFade edge="bottom" height={dockHeight + dockBottom + 28} solid={0.45} />

				<View style={[styles.header, { top: insets.top + 6 }]}>
					<GlassButton icon="chevron-left" accessibilityLabel="Voltar" onPress={goBack} />
					{coordinator ? <ResidentMascot avatar={coordinator.avatar} state={coordinatorState(coordinator.state)} size={32} /> : null}
					<View style={styles.titleBlock}>
						<Text style={styles.title} accessibilityRole="header" numberOfLines={1}>
							{coordinator?.name ?? "Equipe"}
						</Text>
						{computer && computers.length > 1 ? (
							<View style={styles.where} accessible accessibilityLabel={[`Em ${computerName}`, doing].filter(Boolean).join(", ")}>
								<Feather name={computer.icon} size={12} color={color.mute} />
								<Mono style={[styles.whereText, !!doing && styles.whereName]} numberOfLines={1}>
									{computerName}
								</Mono>
								{doing ? (
									<Text style={[styles.subtitle, styles.doing, asking && { color: color.wait }]} numberOfLines={1}>
										· {doing}
									</Text>
								) : null}
							</View>
						) : (
							<Text style={[styles.subtitle, asking && { color: color.wait }]} numberOfLines={1}>
								{doing || "Recebe seus pedidos e passa para quem sabe"}
							</Text>
						)}
					</View>
				</View>

				<RuleSheet
					visible={rule !== null}
					busy={rule !== null && answering.has(`rule:${rule.agentId}`)}
					onKeep={onKeepRule}
					onClose={() => setRule(null)}
				/>

				<JumpPill count={unseen} bottom={dockBottom + dockHeight + 12} onPress={toEnd} />

				<View style={[styles.dock, { bottom: dockBottom }]} onLayout={(event) => setDockHeight(event.nativeEvent.layout.height)}>
					<MentionList agents={matches} onPick={address} />
					{notice ? (
						<Pressable onPress={() => setNotice(null)}>
							<Text style={[styles.notice, notice.error && styles.error]}>{notice.text}</Text>
						</Pressable>
					) : null}
					<ApprovalDock approvals={room.approvals} answering={room.answering} onAnswer={answer} />
					<Glass radius={24} style={styles.card}>
						{away ? <AwayLine name={computerName} /> : null}
						<AttachmentTray attachments={attachments} />
						<DictationStatus dictation={dictation} />
						<TextInput
							ref={input}
							value={text}
							onChangeText={setText}
							selection={forced}
							onSelectionChange={(event) => {
								setSelection(event.nativeEvent.selection);
								setForced(undefined);
							}}
							placeholder={asked.part ? "Ou escreva outra resposta…" : `Mensagem para ${coordinator ? `o ${coordinator.name}` : "a equipe"}`}
							placeholderTextColor={color.faint}
							style={styles.input}
							multiline
							autoCorrect={false}
							autoFocus={!!to}
							editable={!sending && !dictation.listening}
							accessibilityLabel={asked.part ? "Outra resposta" : "Mensagem para a equipe"}
						/>
						<View style={styles.bar}>
							<AttachButton attachments={attachments} disabled={sending} />
							<Pressable onPress={startMention} disabled={sending} accessibilityRole="button" accessibilityLabel="Chamar um agente" hitSlop={4} style={styles.tool}>
								<Feather name="at-sign" size={18} color={color.mute} />
							</Pressable>
							<MicButton dictation={dictation} disabled={sending} />
							<View style={{ flex: 1 }} />
							<Pressable
								onPress={() => {
									haptic("tap");
									void send();
								}}
								disabled={!canSend}
								style={[styles.sendButton, { opacity: canSend ? 1 : 0.4 }]}
								accessibilityRole="button"
								accessibilityLabel="Enviar"
							>
								{sending ? <ActivityIndicator size="small" color={color.accentInk} /> : <Feather name="arrow-up" size={18} color={color.accentInk} />}
							</Pressable>
						</View>
					</Glass>
				</View>
			</View>
		</KeyboardAvoidingView>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		root: { flex: 1, backgroundColor: color.bg },
		frame: { flex: 1 },
		header: { position: "absolute", left: 16, right: 16, flexDirection: "row", alignItems: "center", gap: 10 },
		titleBlock: { flex: 1, minWidth: 0 },
		title: { color: color.fg, fontSize: 16, fontWeight: "600", letterSpacing: -0.2 },
		subtitle: { fontSize: 12.5, color: color.mute, marginTop: 1 },
		where: { flexDirection: "row", alignItems: "center", gap: 5, marginTop: 3, minWidth: 0 },
		whereText: { fontSize: 11, color: color.mute, flexShrink: 1 },
		// What the team does keeps at least half the line.
		whereName: { maxWidth: "50%", flexShrink: 0 },
		doing: { flexShrink: 1, marginTop: 0 },
		listContent: { paddingHorizontal: 16 },
		empty: { color: color.mute, fontSize: 14, lineHeight: 20, marginTop: 24 },
		dock: { position: "absolute", left: 12, right: 12, gap: 8 },
		notice: { color: color.mute, fontSize: 12, paddingHorizontal: 8 },
		error: { color: color.danger },
		card: { paddingHorizontal: 10, paddingTop: 6, paddingBottom: 8 },
		input: { maxHeight: 140, minHeight: 40, color: color.fg, paddingHorizontal: 6, paddingTop: 10, paddingBottom: 6, fontSize: 16 },
		bar: { flexDirection: "row", alignItems: "center", gap: 4 },
		tool: { width: 40, height: 40, alignItems: "center", justifyContent: "center" },
		sendButton: { width: 40, height: 40, borderRadius: 20, backgroundColor: color.accent, alignItems: "center", justifyContent: "center" },
	}),
);
