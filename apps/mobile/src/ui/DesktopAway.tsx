/**
 * The desktop does not answer and a machine does
 * (`docs/mockups/celular-direto-na-maquina.html`): one line on the home that
 * says so, and what a conversation that lives on the desktop shows meanwhile.
 */
import { Pressable, StyleSheet, Text, View } from "react-native";
import { useBackend, useComputers } from "../backend/session";
import { makeStyles, useTheme } from "../theme";
import { haptic } from "./haptics";
import { PlugOff } from "./MachineAway";

/** "A", "A e B", "A, B e C". */
function listed(names: string[]): string {
	return names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} e ${names.at(-1)}`;
}

export function DesktopAwayBar() {
	const { color } = useTheme();
	const styles = useStyles();
	const backend = useBackend();
	const computers = useComputers();
	if (!computers?.homeAway) return null;
	const up = computers.machines.filter((machine) => machine.state.kind === "online").map((machine) => machine.name);
	return (
		<View style={styles.bar} accessibilityRole="alert">
			<PlugOff size={16} color={color.mute} />
			<Text style={styles.barText}>
				{computers.home.name} fora do ar. As tarefas da {listed(up)} seguem normais.
			</Text>
			<Pressable
				onPress={() => {
					haptic("tap");
					backend.reconnectNow();
				}}
				hitSlop={10}
				accessibilityRole="button"
				accessibilityLabel={`Tentar conectar ao ${computers.home.name}`}
			>
				<Text style={styles.action}>Tentar</Text>
			</Pressable>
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
		bar: {
			flexDirection: "row",
			alignItems: "center",
			gap: 12,
			borderWidth: 1,
			borderRadius: 16,
			borderColor: color.border,
			backgroundColor: color.panel,
			paddingHorizontal: 14,
			paddingVertical: 11,
			marginBottom: 12,
		},
		barText: { flex: 1, color: color.fg, fontSize: 13, lineHeight: 18 },
		action: { color: color.fg, fontSize: 13, fontWeight: "600" },
		away: { alignItems: "center", gap: 6, paddingHorizontal: 32, paddingTop: 96 },
		awayTitle: { color: color.fg, fontSize: 17, fontWeight: "600", marginTop: 8, textAlign: "center" },
		awayText: { color: color.mute, fontSize: 14, lineHeight: 20, textAlign: "center" },
	}),
);
