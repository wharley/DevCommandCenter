/**
 * An agent's test of what it did, as a person would do it: the OK it asks
 * for, what it needs from the person and how it ended, like the desktop's
 * card (`test_run_card.rs`). Whoever answers first, here or there, wins.
 */
import {
	clipLength,
	deployProblem,
	MAX_TEST_RETRIES,
	t,
	testFacts,
	testOrigin,
	type TestAnswer,
	type TestFlowStatus,
	type TestRun,
} from "@dcc/mobile-core";
import Feather from "@expo/vector-icons/Feather";
import { router } from "expo-router";
import { useMemo, useRef, useState } from "react";
import { ActivityIndicator, Pressable, StyleSheet, Text, View } from "react-native";
import { isOldComputer, isTestGone, TestRunApi } from "../../backend/testRuns";
import { errorMessage, type Backend } from "../../backend/types";
import { alpha, makeStyles, radius, useTheme, type Palette } from "../../theme";
import { haptic } from "../haptics";
import { Button, Mono } from "../primitives";
import { CodeField } from "./CodeField";
import { ProofRow } from "./ProofRow";
import { Shots } from "./Shots";

type Props = {
	backend: Backend;
	sessionId: string;
	run: TestRun;
	outdated: boolean;
	/** The machine it runs on; null on the computer the phone is paired with. */
	machine: string | null;
	/** The conversation's last test. */
	latest: boolean;
	/** The agent's turn goes on. */
	running: boolean;
	/** Something was answered: read the conversation again. */
	onChanged: () => void;
};

export function TestRunCard({ backend, sessionId, run, outdated, machine, latest, running, onChanged }: Props) {
	const { color } = useTheme();
	const styles = useStyles();
	const api = useMemo(() => new TestRunApi(backend, sessionId, run.id), [backend, sessionId, run.id]);
	const [busy, setBusy] = useState<TestAnswer | "code" | null>(null);
	const [error, setError] = useState<string | null>(null);
	const once = useRef(false);

	const failed = (cause: unknown) => {
		if (isTestGone(cause)) setError("Isto já foi respondido, ou o teste terminou.");
		else if (isOldComputer(cause)) setError("Atualize o DCC no computador que roda esta tarefa para responder daqui.");
		else setError(errorMessage(cause, "Não deu para responder. Tente de novo."));
		onChanged();
	};
	const act = async (what: TestAnswer | "code", run: () => Promise<void>): Promise<boolean> => {
		if (once.current) return false;
		once.current = true;
		setBusy(what);
		setError(null);
		try {
			await run();
			onChanged();
			return true;
		} catch (cause) {
			failed(cause);
			return false;
		} finally {
			once.current = false;
			setBusy(null);
		}
	};
	const answer = (what: TestAnswer) => {
		haptic(what === "stop" || what === "decline" ? "warning" : "success");
		void act(what, () => api.answer(what));
	};
	const said = error ? (
		<Text style={styles.error} accessibilityRole="alert">
			{error}
		</Text>
	) : null;
	const reply = (what: TestAnswer, label: string, variant: "wait" | "soft" | "ghost") => (
		<Button label={label} variant={variant} busy={busy === what} disabled={busy !== null} style={what === "done" ? undefined : { flex: 1 }} onPress={() => answer(what)} />
	);

	const stop = (
		<Pressable
			onPress={() => answer("stop")}
			disabled={busy !== null}
			hitSlop={8}
			style={{ alignSelf: "center", paddingVertical: 4 }}
			accessibilityRole="button"
		>
			<Text style={styles.stop}>{t("testRun.stopTest")}</Text>
		</Pressable>
	);
	const openPage = () => {
		haptic("tap");
		router.push({ pathname: "/test-page", params: { session: sessionId, test: run.id } });
	};

	switch (run.phase) {
		case "asking":
			return (
				<View style={[styles.card, styles.waits]}>
					<Text style={styles.title}>{t("testRun.ask")}</Text>
					{run.production ? (
						<View style={styles.line}>
							<Feather name="alert-triangle" size={14} color={color.wait} style={{ marginTop: 2 }} />
							<Text style={[styles.text, { color: color.fg }]}>{t("testRun.production")}</Text>
						</View>
					) : null}
					<View style={{ gap: 7 }}>
						{testFacts(run, machine).map((fact) => (
							<View key={fact.name} style={styles.fact}>
								<Text style={styles.factName}>{fact.name}</Text>
								{fact.code ? (
									<Mono style={styles.command} selectable>
										{fact.value}
									</Mono>
								) : (
									<Text style={styles.factValue}>{fact.value}</Text>
								)}
							</View>
						))}
					</View>
					{said}
					<View style={styles.buttons}>
						{reply("decline", t("testRun.notNow"), "soft")}
						{reply("start", t("testRun.start"), "wait")}
					</View>
				</View>
			);
		case "needs_person":
			return (
				<View style={[styles.card, styles.waits]}>
					<Text style={styles.title}>{t("testRun.needs")}</Text>
					{run.needs ? <Text style={styles.reason}>{run.needs}</Text> : null}
					{run.code === "none" && run.phonePage ? (
						<Button label="Abrir a página" icon="eye" variant="wait" disabled={busy !== null} onPress={openPage} />
					) : run.code === "none" ? (
						<Text style={styles.text}>Faça na página do teste, no DCC do computador.</Text>
					) : (
						<CodeField state={run.code} busy={busy === "code"} onUse={(code) => act("code", () => api.code(code))} />
					)}
					{said}
					{run.code === "none" && run.phonePage ? (
						<View style={[styles.buttons, { alignItems: "center" }]}>
							<Button label={t("testRun.done")} variant="soft" busy={busy === "done"} disabled={busy !== null} style={{ flex: 1 }} onPress={() => answer("done")} />
							<View style={{ flex: 1 }}>{stop}</View>
						</View>
					) : (
						<>
							{run.code === "none" ? reply("done", t("testRun.done"), "wait") : null}
							{stop}
						</>
					)}
				</View>
			);
		case "running":
			return (
				<View style={styles.card}>
					<View style={styles.line}>
						<ActivityIndicator size="small" color={color.accent} />
						<Text style={[styles.title, { flex: 1 }]}>{t("testRun.running")}</Text>
					</View>
					<Text style={styles.text}>
						{run.deploy.state === "waiting"
							? t("testRun.deployWaiting")
							: run.signIn === "filling"
								? t("testRun.signingIn")
								: testOrigin(run, machine)}
					</Text>
					<Flows run={run} />
					{said}
					<View style={styles.buttons}>{reply("stop", t("testRun.stopTest"), "ghost")}</View>
				</View>
			);
		case "declined":
		case "stopped":
			return (
				<View style={styles.closed}>
					<Feather name="stop-circle" size={14} color={color.mute} />
					<Text style={[styles.text, { flexShrink: 1 }]}>{t(run.phase === "declined" ? "testRun.declined" : "testRun.stopped")}</Text>
				</View>
			);
		default:
			break;
	}
	const noDeploy = deployProblem(run);
	const status: TestFlowStatus = run.phase === "passed" ? "passed" : run.phase === "failed" ? "failed" : "blocked";
	const about = [
		run.notTested.length > 0 ? t("testRun.notTested", { items: run.notTested.join("; ") }) : "",
		run.video.state === "kept"
			? `Vídeo de ${clipLength(run.video.seconds)} no computador${run.proof.state === "sent" && run.proof.pick.video ? " e no PR" : ""}.`
			: "",
		outdated ? t("testRun.outdated") : "",
	].filter(Boolean);
	const fixing = running && latest && run.phase === "failed" && run.attempt <= MAX_TEST_RETRIES;
	return (
		<View style={styles.card}>
			<View style={styles.line}>
				<Sign status={status} size={18} />
				<Text style={[styles.title, { flex: 1 }]}>{t(`testRun.${status}` as "testRun.passed")}</Text>
			</View>
			<Text style={styles.text}>{noDeploy ?? testOrigin(run, machine)}</Text>
			<Shots api={api} run={run} />
			{noDeploy ? null : <Flows run={run} />}
			{about.length > 0 ? (
				<View style={{ gap: 3 }}>
					{about.map((line) => (
						<Text key={line} style={styles.text}>
							{line}
						</Text>
					))}
				</View>
			) : null}
			{fixing ? <Text style={styles.text}>{t("testRun.fixing", { count: run.attempt, total: MAX_TEST_RETRIES })}</Text> : null}
			{said}
			{noDeploy || fixing ? null : <ProofRow api={api} run={run} outdated={outdated} latest={latest} onChanged={onChanged} onError={failed} />}
		</View>
	);
}

function Flows({ run }: { run: TestRun }) {
	const styles = useStyles();
	return (
		<View style={{ gap: 11 }}>
			{run.flows.map((flow, index) => (
				<View key={`${index}-${flow.name}`} style={styles.line}>
					<Sign status={flow.status} size={16} />
					<View style={{ flex: 1, gap: 1 }}>
						<Text style={styles.flow}>{flow.name}</Text>
						{flow.note ? <Text style={styles.text}>{flow.note}</Text> : null}
					</View>
				</View>
			))}
		</View>
	);
}

const SIGNS = {
	passed: { icon: "check-circle", tint: "accent" },
	failed: { icon: "x-circle", tint: "danger" },
	blocked: { icon: "alert-circle", tint: "wait" },
	pending: { icon: "circle", tint: "faint" },
} as const satisfies Record<TestFlowStatus, { icon: keyof typeof Feather.glyphMap; tint: keyof Palette }>;

function Sign({ status, size }: { status: TestFlowStatus; size: number }) {
	const { color } = useTheme();
	const sign = SIGNS[status] ?? SIGNS.pending;
	return <Feather name={sign.icon} size={size} color={color[sign.tint]} style={{ marginTop: 2 }} />;
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		card: {
			borderWidth: 1,
			borderColor: color.border,
			backgroundColor: color.panel,
			borderRadius: radius.lg,
			padding: 14,
			gap: 11,
		},
		waits: { borderColor: alpha(color.waitFill, 0.53), backgroundColor: alpha(color.waitFill, 0.07) },
		title: { color: color.fg, fontSize: 16, fontWeight: "700", letterSpacing: -0.2 },
		reason: { color: color.fg, fontSize: 14, lineHeight: 20 },
		text: { color: color.mute, fontSize: 13, lineHeight: 18 },
		line: { flexDirection: "row", alignItems: "flex-start", gap: 9 },
		flow: { color: color.fg, fontSize: 14, fontWeight: "600", lineHeight: 20 },
		fact: { flexDirection: "row", gap: 8 },
		factName: { width: 92, color: color.mute, fontSize: 13, lineHeight: 18 },
		factValue: { flex: 1, color: color.fg, fontSize: 13, lineHeight: 18 },
		command: { flex: 1, fontSize: 12, lineHeight: 18 },
		buttons: { flexDirection: "row", gap: 8 },
		error: { color: color.danger, fontSize: 13, lineHeight: 18 },
		stop: { color: color.danger, fontSize: 14, fontWeight: "600" },
		closed: { flexDirection: "row", alignItems: "center", gap: 8, paddingHorizontal: 2 },
	}),
);
