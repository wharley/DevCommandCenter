/**
 * What the person has to act on: the demo, or a computer that no longer knows
 * this phone. A computer that is off is not one of them (`NobodyLine.tsx`).
 */
import { Pressable, StyleSheet, Text, View } from "react-native";
import { router } from "expo-router";
import { useConnectionState, useSession } from "../backend/session";
import type { Backend } from "../backend/types";
import { alpha, makeStyles, useTheme } from "../theme";
import { Mono, StateDot } from "./primitives";

export function ConnectionBanner({ backend }: { backend: Backend }) {
	const { color } = useTheme();
	const styles = useStyles();
	const state = useConnectionState(backend);
	const { signOut } = useSession();

	if (backend.mode === "demo") {
		return (
			<View style={[styles.bar, { borderColor: alpha(color.info, 0.35), backgroundColor: alpha(color.info, 0.06) }]}>
				<Mono style={[styles.label, { color: color.info }]}>demonstração</Mono>
				<Text style={styles.text} numberOfLines={1}>
					Dados fictícios, nada sai do celular.
				</Text>
				<Pressable onPress={() => router.push("/pair")} hitSlop={8}>
					<Text style={[styles.action, { color: color.info }]}>Parear</Text>
				</Pressable>
			</View>
		);
	}
	if (state.kind !== "unpaired") return null;
	return (
		<View style={[styles.bar, { borderColor: alpha(color.danger, 0.4), backgroundColor: alpha(color.danger, 0.06) }]}>
			<StateDot state="fail" />
			<Text style={styles.text} numberOfLines={2}>
				O computador não reconhece mais este aparelho.
			</Text>
			<Pressable onPress={() => void signOut()} hitSlop={8}>
				<Text style={[styles.action, { color: color.danger }]}>Parear de novo</Text>
			</Pressable>
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		bar: {
			flexDirection: "row",
			alignItems: "center",
			gap: 10,
			borderWidth: 1,
			borderRadius: 12,
			paddingHorizontal: 12,
			paddingVertical: 9,
			marginBottom: 12,
		},
		label: { fontSize: 10, letterSpacing: 1.5, textTransform: "uppercase" },
		text: { flex: 1, color: color.fg, fontSize: 12, lineHeight: 16 },
		action: { fontSize: 12, fontWeight: "700" },
	}),
);
