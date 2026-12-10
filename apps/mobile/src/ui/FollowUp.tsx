/**
 * Writing while the agent works (`turnQueue.ts` in mobile-core): the
 * "Depois · ↯ Agora" switch beside the field, and the tray of messages that
 * wait for the running turn, each one removable.
 */
import type { FollowUp, QueuedTurn } from "@dcc/mobile-core";
import Feather from "@expo/vector-icons/Feather";
import { ActivityIndicator, Pressable, StyleSheet, Text, View } from "react-native";
import { makeStyles, useTheme } from "../theme";
import { haptic } from "./haptics";
import { Mono } from "./primitives";

export function FollowUpToggle({ value, onChange }: { value: FollowUp; onChange: (next: FollowUp) => void }) {
	const { color } = useTheme();
	const styles = useStyles();
	const option = (kind: FollowUp, label: string) => {
		const on = value === kind;
		const tint = kind === "steer" ? color.info : color.panel;
		return (
			<Pressable
				onPress={() => {
					haptic("select");
					onChange(kind);
				}}
				accessibilityRole="radio"
				accessibilityState={{ selected: on }}
				accessibilityLabel={kind === "steer" ? "Orientar o agente agora" : "Enviar depois do turno"}
				style={[styles.option, on && { backgroundColor: tint }]}
			>
				<Text style={[styles.optionText, { color: on ? (kind === "steer" ? "#ffffff" : color.fg) : color.mute }]}>{label}</Text>
			</Pressable>
		);
	};
	return (
		<View style={styles.toggle} accessibilityRole="radiogroup">
			{option("queue", "Depois")}
			{option("steer", "↯ Agora")}
		</View>
	);
}

export function QueueTray({
	queue,
	removing,
	onRemove,
}: {
	queue: QueuedTurn[];
	removing: ReadonlySet<string>;
	onRemove: (turn: QueuedTurn) => void;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	if (queue.length === 0) return null;
	return (
		<View style={styles.tray}>
			<View style={styles.trayHead}>
				<Text style={styles.trayTitle}>Próximas mensagens · {queue.length}</Text>
				<Text style={styles.trayHint}>saem quando o agente terminar</Text>
			</View>
			{queue.map((turn, index) => (
				<View key={turn.id} style={styles.item}>
					<Mono style={styles.index}>{index + 1}</Mono>
					<Text style={styles.prompt} numberOfLines={1}>
						{turn.prompt}
					</Text>
					<Pressable
						onPress={() => onRemove(turn)}
						disabled={removing.has(turn.id)}
						hitSlop={8}
						accessibilityRole="button"
						accessibilityLabel={`Tirar da fila: ${turn.prompt}`}
						style={styles.remove}
					>
						{removing.has(turn.id) ? (
							<ActivityIndicator size="small" color={color.mute} />
						) : (
							<Feather name="x" size={15} color={color.mute} />
						)}
					</Pressable>
				</View>
			))}
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		toggle: { flexDirection: "row", height: 36, borderRadius: 18, padding: 3, backgroundColor: color.chip },
		option: { justifyContent: "center", paddingHorizontal: 11, borderRadius: 15 },
		optionText: { fontSize: 13, fontWeight: "600" },
		tray: {
			borderRadius: 20,
			paddingHorizontal: 12,
			paddingVertical: 8,
			backgroundColor: color.panel,
			borderWidth: StyleSheet.hairlineWidth,
			borderColor: color.border,
		},
		trayHead: { flexDirection: "row", alignItems: "center", gap: 8, paddingBottom: 2 },
		trayTitle: { flex: 1, color: color.mute, fontSize: 12, fontWeight: "600" },
		trayHint: { color: color.faint, fontSize: 11 },
		item: { flexDirection: "row", alignItems: "center", gap: 10, minHeight: 36 },
		index: { fontSize: 11, color: color.mute, width: 12 },
		prompt: { flex: 1, color: color.fg, fontSize: 14 },
		remove: { width: 32, height: 32, alignItems: "center", justifyContent: "center" },
	}),
);
