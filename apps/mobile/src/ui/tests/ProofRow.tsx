/**
 * What became of a test's result on the pull request, and the way to take
 * it there. Where it would go is asked once per result: it costs a read of
 * the forge on the computer.
 */
import { canProve, t, type ProofLook, type ProofPick, type TestRun } from "@dcc/mobile-core";
import Feather from "@expo/vector-icons/Feather";
import { useEffect, useRef, useState } from "react";
import { ActivityIndicator, Linking, Pressable, StyleSheet, Text, View } from "react-native";
import type { TestRunApi } from "../../backend/testRuns";
import { makeStyles, useTheme } from "../../theme";
import { Button } from "../primitives";
import { ProofSheet } from "./ProofSheet";

export function ProofRow({
	api,
	run,
	outdated,
	latest,
	onChanged,
	onError,
}: {
	api: TestRunApi;
	run: TestRun;
	outdated: boolean;
	/** Only the conversation's last test goes to the pull request. */
	latest: boolean;
	onChanged: () => void;
	onError: (error: unknown) => void;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const [look, setLook] = useState<ProofLook | null>(null);
	const [asking, setAsking] = useState(false);
	const [sending, setSending] = useState(false);
	const [looking, setLooking] = useState(false);
	const once = useRef(false);
	const { proof } = run;
	const offers = latest && canProve(run, outdated);
	const asks = offers && proof.state === "none";
	useEffect(() => {
		if (!asks) return;
		let gone = false;
		// No GitHub repository there: nothing is offered.
		api.look().then(
			(found) => {
				if (!gone) setLook(found);
			},
			() => {},
		);
		return () => {
			gone = true;
		};
	}, [api, asks]);

	const act = async (what: () => Promise<void>) => {
		if (once.current) return;
		once.current = true;
		setAsking(false);
		setSending(true);
		try {
			await what();
			onChanged();
		} catch (error) {
			onError(error);
		} finally {
			once.current = false;
			setSending(false);
		}
	};
	const send = (pick: ProofPick, install = false) => void act(() => api.send({ ...pick, language: "pt" }, install));

	/** The pull request may have opened since the card was drawn. */
	const ask = async () => {
		setLooking(true);
		try {
			setLook(await api.look());
			setAsking(true);
		} catch (error) {
			onError(error);
		} finally {
			setLooking(false);
		}
	};

	const line = (icon: "git-pull-request" | "alert-circle", tint: string, text: string, action?: { label: string; run: () => void }) => (
		<View style={styles.line}>
			<Feather name={icon} size={15} color={tint} style={{ marginTop: 2 }} />
			<Text style={styles.text}>{text}</Text>
			{action ? (
				<Pressable onPress={action.run} hitSlop={10} accessibilityRole="button">
					<Text style={styles.action}>{action.label}</Text>
				</Pressable>
			) : null}
		</View>
	);

	if (sending) {
		return (
			<View style={styles.line}>
				<ActivityIndicator size="small" color={color.mute} />
				<Text style={styles.text}>
					{look?.number || proof.number
						? t("testRun.proof.sending", { number: look?.number || proof.number })
						: t("testRun.proof.saving")}
				</Text>
			</View>
		);
	}
	if (proof.state === "sent") {
		const sent = t("testRun.proof.sent", { number: proof.number });
		return line(
			"git-pull-request",
			color.accent,
			proof.error ? `${sent}. ${t("testRun.proof.missing", { error: proof.error })}` : sent,
			proof.url.startsWith("https://") ? { label: t("testRun.proof.open"), run: () => void Linking.openURL(proof.url) } : undefined,
		);
	}
	if (!offers) {
		return latest && outdated && proof.state !== "none" ? line("git-pull-request", color.mute, t("testRun.proof.outdated")) : null;
	}
	if (proof.state === "waiting") {
		return line("git-pull-request", color.mute, t("testRun.proof.waiting"), {
			label: t("testRun.proof.forget"),
			run: () => void act(() => api.forget()),
		});
	}
	if (proof.state === "old_cli") {
		return (
			<View style={{ gap: 10 }}>
				{line("alert-circle", color.wait, t("testRun.proof.oldCli"))}
				<Button label={t("testRun.proof.install")} onPress={() => send(proof.pick, true)} />
			</View>
		);
	}
	if (proof.state === "failed") {
		const files = proof.pick.shots.length > 0 || proof.pick.video;
		return (
			<View style={{ gap: 10 }}>
				{line("alert-circle", color.wait, t("testRun.proof.failed", { error: proof.error }))}
				<View style={{ flexDirection: "row", gap: 8 }}>
					{files ? (
						<Button
							label={t("testRun.proof.textOnly")}
							variant="ghost"
							style={{ flex: 1 }}
							onPress={() => send({ shots: [], video: false })}
						/>
					) : null}
					<Button label={t("testRun.proof.retry")} style={{ flex: 1 }} onPress={() => send(proof.pick)} />
				</View>
			</View>
		);
	}
	if (!look) return null;
	return (
		<>
			<Button
				label={look.number ? t("testRun.proof.take", { number: look.number }) : t("testRun.proof.takeLater")}
				icon="git-pull-request"
				variant={run.phase === "passed" ? "primary" : "ghost"}
				busy={looking}
				onPress={() => void ask()}
			/>
			<ProofSheet api={api} run={run} look={look} visible={asking} onClose={() => setAsking(false)} onSend={(pick) => send(pick)} />
		</>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		line: { flexDirection: "row", alignItems: "flex-start", gap: 9 },
		text: { flex: 1, color: color.mute, fontSize: 13, lineHeight: 18 },
		action: { color: color.fg, fontSize: 13, lineHeight: 18, fontWeight: "600" },
	}),
);
