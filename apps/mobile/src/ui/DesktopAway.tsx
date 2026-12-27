/**
 * The desktop is off: nothing on the home says so, only what lives on it
 * (`docs/mockups/celular-mac-desligado.html`).
 */
import { StyleSheet, Text, View } from "react-native";
import { makeStyles, useTheme } from "../theme";
import { PlugOff } from "./MachineAway";
import { Mono } from "./primitives";

/** Atop a field that cannot send: whose computer is away. A long name gives way; "fora do ar" never does. */
export function AwayLine({ name }: { name: string }) {
	const { color } = useTheme();
	const styles = useStyles();
	return (
		<View style={styles.line} accessibilityLabel={`${name} fora do ar`}>
			<PlugOff size={13} color={color.mute} />
			<Mono style={styles.lineText} numberOfLines={1}>
				{name}
			</Mono>
			<Mono style={[styles.lineText, styles.lineWord]}>fora do ar</Mono>
		</View>
	);
}

/** In place of a conversation this phone has not read yet. */
export function ConversationAway({ name }: { name: string }) {
	const { color } = useTheme();
	const styles = useStyles();
	return (
		<View style={styles.away}>
			<PlugOff size={20} color={color.mute} />
			<Text style={styles.awayTitle}>{name} fora do ar</Text>
			<Text style={styles.awayText}>A conversa está nele e abre quando ele voltar.</Text>
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		line: { flexDirection: "row", alignItems: "center", gap: 5, marginHorizontal: 4, minWidth: 0 },
		lineText: { fontSize: 11, color: color.mute, flexShrink: 1 },
		lineWord: { flexShrink: 0 },
		away: { alignItems: "center", gap: 6, paddingHorizontal: 32, paddingTop: 96 },
		awayTitle: { color: color.fg, fontSize: 17, fontWeight: "600", marginTop: 8, textAlign: "center" },
		awayText: { color: color.mute, fontSize: 14, lineHeight: 20, textAlign: "center" },
	}),
);
