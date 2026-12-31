/** "Levar ao PR": what goes in the comment, before it goes. */
import { clipLength, t, type ProofLook, type ProofPick, type TestRun } from "@dcc/mobile-core";
import Feather from "@expo/vector-icons/Feather";
import { useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import type { TestRunApi } from "../../backend/testRuns";
import { alpha, makeStyles, radius, useTheme } from "../../theme";
import { haptic } from "../haptics";
import { PickerSheet } from "../PickerSheet";
import { Button, Mono } from "../primitives";
import { Shot } from "./Shots";

/** 0 stands for the video. */
const VIDEO = 0;

export function ProofSheet({
	api,
	run,
	look,
	visible,
	onClose,
	onSend,
}: {
	api: TestRunApi;
	run: TestRun;
	look: ProofLook;
	visible: boolean;
	onClose: () => void;
	onSend: (pick: ProofPick) => void;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const kept = [
		...(run.video.state === "kept" ? [VIDEO] : []),
		...Array.from({ length: run.shots }, (_, index) => index + 1),
	];
	const [left, setLeft] = useState<Set<number>>(() => new Set());
	const toggle = (number: number) => {
		haptic("select");
		setLeft((now) => {
			const next = new Set(now);
			if (!next.delete(number)) next.add(number);
			return next;
		});
	};
	const pairs: number[][] = [];
	for (let at = 0; at < kept.length; at += 2) pairs.push(kept.slice(at, at + 2));
	const { number, repository } = look;
	return (
		<PickerSheet
			visible={visible}
			title={number ? t("testRun.proof.take", { number }) : t("testRun.proof.takeLater")}
			onClose={onClose}
		>
			<Text style={styles.about}>{t(number ? "testRun.proof.about" : "testRun.proof.aboutLater", { repository })}</Text>
			{pairs.map((pair) => (
				<View key={pair[0]} style={styles.row}>
					{pair.map((one) => {
						const on = !left.has(one);
						return (
							<Pressable
								key={one}
								onPress={() => toggle(one)}
								style={[styles.tile, !on && { opacity: 0.55 }]}
								accessibilityRole="checkbox"
								accessibilityState={{ checked: on }}
								accessibilityLabel={one === VIDEO ? "Vídeo" : `Imagem ${one}`}
							>
								<Shot api={api} number={one} />
								{one === VIDEO ? (
									<>
										<View style={styles.play}>
											<Feather name="play" size={14} color="#fff" />
										</View>
										<Mono style={styles.length}>{clipLength(run.video.seconds)}</Mono>
									</>
								) : null}
								<View style={[styles.check, on && { backgroundColor: color.accent, borderColor: color.accent }]}>
									{on ? <Feather name="check" size={13} color={color.accentInk} /> : null}
								</View>
							</Pressable>
						);
					})}
					{pair.length === 1 && pairs.length > 1 ? <View style={{ flex: 1 }} /> : null}
				</View>
			))}
			{kept.length > 0 ? <Text style={styles.hint}>Toque para tirar uma imagem ou o vídeo.</Text> : null}
			<View style={[styles.notice, !look.private && styles.public]}>
				<Feather
					name={look.private ? "eye" : "alert-triangle"}
					size={14}
					color={look.private ? color.mute : color.wait}
					style={{ marginTop: 2 }}
				/>
				<Text style={[styles.noticeText, !look.private && { color: color.fg }]}>
					{t(look.private ? "testRun.proof.private" : "testRun.proof.public")}
				</Text>
			</View>
			<View style={styles.row}>
				<Button label={t("testRun.proof.cancel")} variant="soft" style={{ flex: 1 }} onPress={onClose} />
				<Button
					label={t(number ? "testRun.proof.confirm" : "testRun.proof.confirmLater")}
					style={{ flex: 1.3 }}
					onPress={() => {
						haptic("success");
						onSend({ shots: kept.filter((one) => one !== VIDEO && !left.has(one)), video: kept.includes(VIDEO) && !left.has(VIDEO), language: "pt" });
					}}
				/>
			</View>
		</PickerSheet>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		about: { color: color.mute, fontSize: 13, lineHeight: 18 },
		row: { flexDirection: "row", gap: 8 },
		tile: {
			flex: 1,
			height: 96,
			borderRadius: 10,
			borderWidth: 1,
			borderColor: color.border,
			backgroundColor: color.elevated,
			overflow: "hidden",
		},
		play: {
			position: "absolute",
			alignSelf: "center",
			top: 32,
			width: 32,
			height: 32,
			borderRadius: 16,
			backgroundColor: "rgba(20,20,20,0.75)",
			alignItems: "center",
			justifyContent: "center",
			paddingLeft: 2,
		},
		length: { position: "absolute", right: 6, bottom: 6, fontSize: 11, color: "#fff", backgroundColor: "rgba(20,20,20,0.75)", borderRadius: 4, paddingHorizontal: 5, overflow: "hidden" },
		check: {
			position: "absolute",
			left: 6,
			top: 6,
			width: 22,
			height: 22,
			borderRadius: 6,
			borderWidth: 1.5,
			borderColor: color.mute,
			backgroundColor: color.bg,
			alignItems: "center",
			justifyContent: "center",
		},
		hint: { color: color.mute, fontSize: 12 },
		notice: { flexDirection: "row", gap: 8, paddingVertical: 4 },
		public: { padding: 10, borderRadius: radius.sm, backgroundColor: alpha(color.waitFill, 0.12) },
		noticeText: { flex: 1, color: color.mute, fontSize: 12.5, lineHeight: 18 },
	}),
);
