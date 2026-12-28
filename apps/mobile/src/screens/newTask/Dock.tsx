/** The field at the bottom of the home, at rest: a request to write, or the one left unfinished. */
import Feather from "@expo/vector-icons/Feather";
import { Pressable, StyleSheet, Text, View } from "react-native";
import { makeStyles, useTheme } from "../../theme";
import { Glass } from "../../ui/glass";
import { haptic } from "../../ui/haptics";

export function Dock({
	icon,
	text,
	draft,
	trailing,
	disabled,
	accessibilityLabel,
	onPress,
}: {
	icon: keyof typeof Feather.glyphMap;
	text: string;
	/** What was being written, shown in place of `text`. */
	draft?: string | null;
	/** It opens another screen instead of growing here. */
	trailing?: keyof typeof Feather.glyphMap;
	disabled?: boolean;
	accessibilityLabel: string;
	onPress: () => void;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	return (
		<Pressable
			onPress={() => {
				haptic("tap");
				onPress();
			}}
			disabled={disabled}
			style={disabled && { opacity: 0.55 }}
			accessibilityRole="button"
			accessibilityLabel={draft ? `Continuar o rascunho: ${draft}` : accessibilityLabel}
		>
			<Glass interactive style={styles.field}>
				<View style={styles.icon}>
					<Feather name={draft ? "edit-3" : icon} size={18} color={draft ? color.accent : color.fg} />
				</View>
				<Text style={[styles.text, draft ? { color: color.fg } : null]} numberOfLines={1}>
					{draft ? draft.replace(/\s+/g, " ") : text}
				</Text>
				{draft ? <Text style={styles.tag}>Rascunho</Text> : trailing ? <Feather name={trailing} size={18} color={color.mute} /> : null}
			</Glass>
		</Pressable>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		field: { flexDirection: "row", alignItems: "center", gap: 12, height: 56, paddingLeft: 8, paddingRight: 18 },
		icon: { width: 40, height: 40, borderRadius: 999, alignItems: "center", justifyContent: "center", backgroundColor: color.chip },
		text: { flex: 1, color: color.mute, fontSize: 15 },
		tag: { color: color.accent, fontSize: 12, fontWeight: "600" },
	}),
);
