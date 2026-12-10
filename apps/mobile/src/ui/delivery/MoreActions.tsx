/**
 * The task's other actions, quiet at the end of the sheet: bring the base
 * in, complete, archive. Each one asks first in the screen.
 */
import { makeStyles, useTheme } from "@/theme";
import { haptic } from "@/ui/haptics";
import Feather from "@expo/vector-icons/Feather";
import { ActivityIndicator, Pressable, StyleSheet, Text, View } from "react-native";

type Action = { key: string; label: string; icon?: keyof typeof Feather.glyphMap; danger?: boolean; busy?: boolean; onPress: () => void };

export function MoreActions({ actions, disabled }: { actions: Array<Action | null>; disabled: boolean }) {
	const { color } = useTheme();
	const styles = useStyles();
	return (
		<View style={styles.row}>
			{actions.filter((a): a is Action => a !== null).map((action) => (
				<Pressable
					key={action.key}
					onPress={() => {
						haptic("tap");
						action.onPress();
					}}
					disabled={disabled}
					accessibilityRole="button"
					accessibilityState={{ disabled, busy: !!action.busy }}
					style={({ pressed }) => [styles.pill, action.danger && styles.danger, disabled && { opacity: 0.45 }, pressed && { opacity: 0.7 }]}
				>
					{action.busy ? (
						<ActivityIndicator size="small" color={color.mute} />
					) : action.icon ? (
						<Feather name={action.icon} size={14} color={action.danger ? color.danger : color.mute} />
					) : null}
					<Text style={[styles.text, action.danger && { color: color.danger }]}>{action.label}</Text>
				</Pressable>
			))}
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		row: { flexDirection: "row", flexWrap: "wrap", gap: 8, paddingHorizontal: 2 },
		pill: {
			flexDirection: "row",
			alignItems: "center",
			gap: 6,
			height: 38,
			paddingHorizontal: 12,
			borderRadius: 19,
			borderWidth: StyleSheet.hairlineWidth,
			borderColor: color.border,
		},
		danger: { borderColor: "transparent" },
		text: { color: color.fg, fontSize: 13, fontWeight: "500" },
	}),
);
