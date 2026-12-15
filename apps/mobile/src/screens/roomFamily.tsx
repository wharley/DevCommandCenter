/**
 * The conversation's families on the phone, as the desktop's
 * `room_family.rs` and the approved mockup draw them: a system line — who
 * did what on one quiet centered line ("→ QA foi chamado por Frontend"),
 * the only red one a stop, with its action — and the work card: the
 * agent's face, the task, a chip for where it stands, what it does or what
 * it changed, and its buttons.
 */
import type { ClayBadge, ClayPose, ResidentAgentAvatar } from "@dcc/mobile-core";
import { alpha, makeStyles, radius, useTheme } from "@/theme";
import { haptic } from "@/ui/haptics";
import { ResidentMascot } from "@/ui/ResidentMascot";
import { ActivityIndicator, Pressable, StyleSheet, Text, View } from "react-native";
import type { ReactNode } from "react";

type Face = Pick<ResidentAgentAvatar, "shape" | "color">;

/** "→ [face] Name text", centered; `bad` is the one red line. */
export function SysLine({
	face,
	name,
	text,
	bad = false,
	action,
}: {
	face?: Face | null;
	name: string;
	text: string;
	bad?: boolean;
	action?: { label: string; busy: boolean; onPress: () => void } | null;
}) {
	const styles = useStyles();
	return (
		<View style={styles.sys} accessible={!action} accessibilityLabel={`${name} ${text}`}>
			<Text style={[styles.sysText, bad && styles.bad]}>→</Text>
			{face ? <ResidentMascot avatar={face} state="watching" badge={null} size={16} /> : null}
			<Text style={[styles.sysText, bad && styles.bad]} numberOfLines={2}>
				{name ? <Text style={[styles.sysName, bad && styles.bad]}>{name} </Text> : null}
				{text}
			</Text>
			{action ? (
				<Pressable
					onPress={() => {
						haptic("tap");
						action.onPress();
					}}
					disabled={action.busy}
					accessibilityRole="button"
					hitSlop={8}
				>
					{action.busy ? <ActivityIndicator size="small" /> : <Text style={[styles.sysAction, bad && styles.bad]}>{action.label}</Text>}
				</Pressable>
			) : null}
		</View>
	);
}

/** `wait`: a task in the queue, waiting for a place. */
export type WorkTone = "run" | "ok" | "bad" | "wait";

const CHIP: Record<WorkTone, string> = { run: "trabalhando", ok: "pronto", bad: "falhou", wait: "na fila" };
const MOOD: Record<WorkTone, { pose: ClayPose; badge: ClayBadge | null }> = {
	run: { pose: "working", badge: "running" },
	ok: { pose: "done", badge: "done" },
	bad: { pose: "failed", badge: "failed" },
	wait: { pose: "idle", badge: null },
};

/** One button of the card's foot. */
export type WorkButton = { label: string; onPress: () => void; busy?: boolean; accessibilityLabel?: string };

export function WorkCard({
	face,
	title,
	tone,
	children,
	buttons,
}: {
	face: Face | null;
	title: string;
	tone: WorkTone;
	/** The line under the title: what it does now, or what it changed. */
	children: ReactNode;
	buttons: WorkButton[];
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const tint = tone === "run" ? color.info : tone === "ok" ? color.accent : tone === "wait" ? color.mute : color.danger;
	const mood = MOOD[tone];
	return (
		<View style={styles.card} accessibilityLabel={`${title}, ${CHIP[tone]}`}>
			<View style={styles.head}>
				{face ? <ResidentMascot avatar={face} state="watching" pose={mood.pose} badge={mood.badge} size={24} /> : null}
				<Text style={styles.title} numberOfLines={1}>
					{title}
				</Text>
				<View style={[styles.chip, { backgroundColor: alpha(tint, 0.14) }]}>
					<Text style={[styles.chipText, { color: tint }]}>{CHIP[tone]}</Text>
				</View>
			</View>
			<View style={styles.now}>{children}</View>
			{buttons.length > 0 ? (
				<View style={styles.buttons}>
					{buttons.map((button) => (
						<Pressable
							key={button.label}
							onPress={() => {
								haptic("tap");
								button.onPress();
							}}
							disabled={button.busy}
							accessibilityRole="button"
							accessibilityLabel={button.accessibilityLabel ?? button.label}
							style={({ pressed }) => [styles.button, pressed && { opacity: 0.7 }]}
						>
							{button.busy ? <ActivityIndicator size="small" color={color.mute} /> : <Text style={styles.buttonText}>{button.label}</Text>}
						</Pressable>
					))}
				</View>
			) : null}
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		sys: { alignSelf: "center", flexDirection: "row", alignItems: "center", gap: 6, maxWidth: "100%", paddingHorizontal: 8 },
		sysText: { color: color.mute, fontSize: 12.5, flexShrink: 1 },
		sysName: { color: color.fg, fontWeight: "500" },
		sysAction: { color: color.mute, fontSize: 12.5, textDecorationLine: "underline" },
		bad: { color: color.danger },
		card: { borderWidth: 1, borderColor: color.border, borderRadius: 14, backgroundColor: color.panel, paddingHorizontal: 12, paddingVertical: 10 },
		head: { flexDirection: "row", alignItems: "center", gap: 8 },
		title: { flex: 1, minWidth: 0, color: color.fg, fontSize: 14, fontWeight: "600" },
		chip: { height: 22, paddingHorizontal: 8, borderRadius: 11, justifyContent: "center" },
		chipText: { fontSize: 11.5, fontWeight: "500" },
		now: { marginTop: 2 },
		buttons: { flexDirection: "row", gap: 8, marginTop: 10 },
		button: {
			height: 32,
			paddingHorizontal: 12,
			borderRadius: radius.sm + 2,
			borderWidth: 1,
			borderColor: color.border,
			backgroundColor: color.panel,
			alignItems: "center",
			justifyContent: "center",
		},
		buttonText: { color: color.fg, fontSize: 13.5, fontWeight: "500" },
	}),
);
