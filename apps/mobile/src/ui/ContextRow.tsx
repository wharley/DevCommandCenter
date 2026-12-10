/**
 * A quiet row above the Nova tarefa composer that names one choice — the
 * project, where it runs, the access level — and opens its sheet (after
 * Synara's "machine · project · local · branch" lines).
 */
import Feather from "@expo/vector-icons/Feather";
import type { ReactNode } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import { makeStyles, useTheme } from "../theme";
import { haptic } from "./haptics";

export function ContextRow({
	leading,
	label,
	detail,
	accessibilityLabel,
	onPress,
}: {
	leading: ReactNode;
	label: string;
	detail?: string | null;
	accessibilityLabel: string;
	onPress?: () => void;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	return (
		<Pressable
			onPress={
				onPress
					? () => {
							haptic("select");
							onPress();
						}
					: undefined
			}
			disabled={!onPress}
			accessibilityRole="button"
			accessibilityLabel={accessibilityLabel}
			style={({ pressed }) => [styles.row, pressed && { opacity: 0.6 }]}
		>
			<View style={styles.leading}>{leading}</View>
			<Text style={styles.label} numberOfLines={1}>
				{label}
				{detail ? <Text style={{ color: color.mute }}> · {detail}</Text> : null}
			</Text>
			{onPress ? <Feather name="chevron-down" size={15} color={color.mute} /> : null}
		</Pressable>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		row: { flexDirection: "row", alignItems: "center", gap: 12, minHeight: 46 },
		leading: { width: 22, alignItems: "center" },
		label: { flex: 1, color: color.fg, fontSize: 16 },
	}),
);
