/**
 * The pull request cards under a task of the team's conversation, on the
 * phone (the desktop's `room_pr_ask_view.rs`): "Abrir PR de <branch> em
 * <projeto>?" and "Fazer merge do PR #N em <base>?", with "Agora não"
 * before the button that acts. "Agora" sends the task's changes and opens
 * its pull request through the delivery's own route, with the text DCC
 * writes; "Sim, fazer merge" merges through the delivery's merge. A
 * refusal shows on the card, which stays open. The answers are the
 * desktop's, so a card answered on one screen is answered on the other.
 * Only a tap answers.
 */
import {
	parsePrAnswers,
	prCards,
	t,
	type DeliveryForge,
	type DeliverySummary,
	type PrAnswer,
	type PrAnswers,
	type PrCards,
	type ResidentAgent,
	type RoomLine,
	type RoomTask,
} from "@dcc/mobile-core";
import { useCallback, useEffect, useRef, useState } from "react";
import { Linking, StyleSheet, Text, View } from "react-native";
import { useBackend } from "@/backend/session";
import { errorMessage } from "@/backend/types";
import { alpha, makeStyles, radius } from "@/theme";
import { haptic } from "@/ui/haptics";
import { Button, Mono } from "@/ui/primitives";
import { ResidentMascot } from "@/ui/ResidentMascot";

/** Past this, a task's cards are history and are not read. */
const READ_WINDOW_MS = 24 * 60 * 60 * 1000;
const SLOW = { timeoutMs: 180_000 };

type Read = { summary: DeliverySummary; forge: DeliveryForge | null; answers: PrAnswers };

/** What the cards rest on, read again after each answer. */
function useAskFacts(task: RoomTask, line: RoomLine): { read: Read | null; reload: () => Promise<void> } {
	const backend = useBackend();
	const [read, setRead] = useState<Read | null>(null);
	const alive = useRef(true);
	const settled = task.state === "turnEnded" || task.state === "closed";
	const recent = Date.now() - Date.parse(line.at) <= READ_WINDOW_MS;
	const reload = useCallback(async () => {
		const base = `/api/v1/mobile/workspaces/${encodeURIComponent(task.workspaceId)}`;
		const query = `agentId=${encodeURIComponent(line.agentId)}&endedAt=${encodeURIComponent(line.at)}`;
		try {
			// An older desktop has no shared answers: no card rather than one asking twice.
			const [summary, answers] = await Promise.all([
				backend.request<DeliverySummary>("GET", `${base}/delivery`),
				backend.request<unknown>("GET", `${base}/pr-ask?${query}`).then(parsePrAnswers),
			]);
			const forge = await backend.request<DeliveryForge>("GET", `${base}/delivery/forge`, undefined, { timeoutMs: 60_000 }).catch(() => null);
			if (alive.current) setRead({ summary, forge, answers });
		} catch {
			// A task gone from the computer, or no route: nothing to ask.
		}
	}, [backend, task.workspaceId, line.agentId, line.at]);
	useEffect(() => {
		alive.current = true;
		if (settled && recent) void reload();
		return () => {
			alive.current = false;
		};
	}, [settled, recent, reload]);
	return { read, reload };
}

export function PrAskCards({ task, line, agent }: { task: RoomTask; line: RoomLine; agent: ResidentAgent }) {
	const backend = useBackend();
	const { read, reload } = useAskFacts(task, line);
	const [busy, setBusy] = useState<"ship" | "merge" | "answer" | null>(null);
	const [refused, setRefused] = useState<{ ship?: string; merge?: string }>({});
	if (!read) return null;
	const cards: PrCards = prCards({ task, reportedAt: line.at, now: Date.now(), ...read });
	if (!cards.ship && !cards.merge) return null;
	const base = `/api/v1/mobile/workspaces/${encodeURIComponent(task.workspaceId)}`;

	const answer = async (given: PrAnswer, number?: number) => {
		setBusy("answer");
		try {
			await backend.request("POST", `${base}/pr-ask`, { answer: given, number: number ?? null });
			haptic("tap");
			await reload();
		} catch (err) {
			setRefused((current) => ({ ...current, [number ? "merge" : "ship"]: errorMessage(err, "o computador não respondeu") }));
		} finally {
			setBusy(null);
		}
	};
	const shipNow = async () => {
		setBusy("ship");
		setRefused((current) => ({ ...current, ship: undefined }));
		try {
			await backend.request(
				"POST",
				`${base}/delivery/request`,
				{ title: null, body: null, draft: false, includeLocalChanges: true, changesToken: read.summary.changesToken },
				SLOW,
			);
			await backend.request("POST", `${base}/pr-ask`, { answer: "opened", number: null });
			haptic("success");
			await reload();
		} catch (err) {
			haptic("warning");
			setRefused((current) => ({ ...current, ship: errorMessage(err, "o computador não respondeu") }));
		} finally {
			setBusy(null);
		}
	};
	const mergeNow = async (number: number) => {
		setBusy("merge");
		setRefused((current) => ({ ...current, merge: undefined }));
		try {
			await backend.request("POST", `${base}/delivery/merge`, undefined, SLOW);
			await backend.request("POST", `${base}/pr-ask`, { answer: "merged", number });
			haptic("success");
			await reload();
		} catch (err) {
			haptic("warning");
			setRefused((current) => ({ ...current, merge: errorMessage(err, "o computador não respondeu") }));
			await reload();
		} finally {
			setBusy(null);
		}
	};

	const { ship, merge } = cards;
	return (
		<View style={{ gap: 8 }}>
			{ship ? (
				<Card
					agent={agent}
					title={ship.title}
					code={ship.branch}
					pending={ship.state === "pending"}
					facts={ship.state === "pending" ? ship.facts : []}
					said={
						refused.ship && ship.state === "pending"
							? { text: t("agents.prAsk.refused", { reason: refused.ship }), bad: true }
							: ship.state === "opened"
								? { text: ship.said }
								: ship.state === "notNow"
									? { text: t("agents.prAsk.notNow") }
									: null
					}
					buttons={
						ship.state === "pending"
							? [
									{ label: t("agents.prAsk.notNow"), variant: "ghost", disabled: busy !== null, onPress: () => void answer("notNow") },
									{
										label: busy === "ship" ? t("agents.prAsk.ship.sending") : t("agents.prAsk.ship.now"),
										variant: "primary",
										busy: busy === "ship",
										disabled: busy !== null,
										onPress: () => void shipNow(),
									},
								]
							: ship.state === "opened" && ship.url
								? [{ label: t("agents.prAsk.ship.openRequest"), variant: "ghost", onPress: () => void Linking.openURL(ship.url!) }]
								: ship.state === "notNow"
									? [{ label: t("agents.prAsk.askAgain"), variant: "ghost", disabled: busy !== null, onPress: () => void answer("askAgain") }]
									: []
					}
				/>
			) : null}
			{merge ? (
				<Card
					agent={agent}
					title={merge.title}
					code={merge.base}
					pending={merge.state === "pending"}
					facts={merge.state === "pending" ? merge.facts : []}
					held={merge.state === "pending" ? merge.held : null}
					said={
						refused.merge && merge.state === "pending"
							? { text: t("agents.prAsk.merge.refused", { reason: refused.merge }), bad: true }
							: merge.state === "answered"
								? { text: merge.said }
								: null
					}
					buttons={
						merge.state === "pending"
							? [
									{ label: t("agents.prAsk.notNow"), variant: "ghost", disabled: busy !== null, onPress: () => void answer("notNow", merge.number) },
									{
										label: busy === "merge" ? t("agents.prAsk.merge.merging") : t("agents.prAsk.merge.now"),
										variant: "primary",
										busy: busy === "merge",
										disabled: busy !== null || merge.held !== null,
										onPress: () => void mergeNow(merge.number),
									},
								]
							: []
					}
				/>
			) : null}
		</View>
	);
}

type CardButton = { label: string; variant: "primary" | "ghost"; onPress: () => void; busy?: boolean; disabled?: boolean };

function Card({
	agent,
	title,
	code,
	pending,
	facts,
	held = null,
	said,
	buttons,
}: {
	agent: ResidentAgent;
	title: string;
	/** The branch or base, set in code type inside the question. */
	code: string;
	pending: boolean;
	facts: string[];
	held?: string | null;
	said: { text: string; bad?: boolean } | null;
	buttons: CardButton[];
}) {
	const styles = useStyles();
	const at = code ? title.indexOf(code) : -1;
	return (
		<View style={[styles.card, pending && styles.pending]} accessibilityLabel={title}>
			<View style={styles.head}>
				<ResidentMascot avatar={agent.avatar} state="watching" badge={null} size={24} />
				<Text style={styles.question}>
					{at >= 0 ? (
						<>
							{title.slice(0, at)}
							<Mono style={styles.code}>{code}</Mono>
							{title.slice(at + code.length)}
						</>
					) : (
						title
					)}
				</Text>
			</View>
			{facts.length > 0 || held ? (
				<View style={styles.facts}>
					{facts.map((fact) => (
						<Text key={fact} style={styles.fact}>
							{fact}
						</Text>
					))}
					{held ? <Text style={[styles.fact, styles.held]}>{held}</Text> : null}
				</View>
			) : null}
			{said ? <Text style={[styles.said, said.bad && styles.bad]}>{said.text}</Text> : null}
			{buttons.length > 0 ? (
				<View style={styles.buttons}>
					{buttons.map((button) => (
						<Button
							key={button.label}
							label={button.label}
							variant={button.variant}
							busy={button.busy}
							disabled={button.disabled}
							onPress={button.onPress}
							style={styles.button}
						/>
					))}
				</View>
			) : null}
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		card: { borderWidth: 1, borderColor: color.border, borderRadius: radius.md + 2, backgroundColor: color.panel, paddingHorizontal: 12, paddingVertical: 11, gap: 6 },
		pending: { borderColor: alpha(color.wait, 0.55) },
		head: { flexDirection: "row", alignItems: "flex-start", gap: 8 },
		question: { flex: 1, minWidth: 0, color: color.fg, fontSize: 14, fontWeight: "600", lineHeight: 20 },
		code: { fontSize: 12.5, color: color.fg },
		facts: { marginLeft: 32, gap: 2 },
		fact: { color: color.mute, fontSize: 13 },
		held: { color: color.wait },
		said: { marginLeft: 32, color: color.mute, fontSize: 13 },
		bad: { color: color.danger },
		buttons: { flexDirection: "row", gap: 8, marginLeft: 32, marginTop: 4 },
		button: { height: 34, paddingHorizontal: 14 },
	}),
);
