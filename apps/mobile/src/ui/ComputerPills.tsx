/**
 * Whose team is on screen (`docs/mockups/agentes-na-vps-celular.html`): one
 * pill per computer, the shown one filled, one that is away dashed and faded,
 * and an amber dot where somebody waits for the person. Long names give way.
 */
import type { TeamComputer } from "@/backend/teamComputers";
import { makeStyles, useTheme } from "@/theme";
import { haptic } from "@/ui/haptics";
import Feather from "@expo/vector-icons/Feather";
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native";

type Props = {
	computers: TeamComputer[];
	shown: TeamComputer;
	waits: (computer: TeamComputer) => boolean;
	onChoose: (computer: string | null) => void;
};

export function ComputerPills({ computers, shown, waits, onChoose }: Props) {
	const styles = useStyles();
	const many = computers.length > 2;
	const pills = computers.map((computer, index) => (
		<Pill
			key={computer.id ?? "home"}
			computer={computer}
			on={computer.id === shown.id}
			waiting={waits(computer)}
			// Two share the line: the desktop keeps its name, the machine's gives way.
			fit={many ? styles.scrolled : index === 0 ? styles.first : styles.second}
			onPress={() => {
				if (computer.id === shown.id) return;
				haptic("select");
				onChoose(computer.id);
			}}
		/>
	));
	if (!many) {
		return (
			<View style={[styles.row, styles.close]} accessibilityRole="tablist">
				{pills}
			</View>
		);
	}
	return (
		<ScrollView
			horizontal
			showsHorizontalScrollIndicator={false}
			style={styles.close}
			contentContainerStyle={styles.row}
			accessibilityRole="tablist"
		>
			{pills}
		</ScrollView>
	);
}

function Pill({
	computer,
	on,
	waiting,
	fit,
	onPress,
}: {
	computer: TeamComputer;
	on: boolean;
	waiting: boolean;
	fit: object;
	onPress: () => void;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const ink = on ? color.bg : color.mute;
	const said = [computer.name, computer.away ? "fora do ar" : null, waiting ? "alguém espera você" : null].filter(Boolean);
	return (
		<Pressable
			onPress={onPress}
			hitSlop={{ top: 6, bottom: 6 }}
			accessibilityRole="tab"
			accessibilityState={{ selected: on }}
			accessibilityLabel={`Equipe de ${said.join(", ")}`}
			style={[styles.pill, fit, on && styles.on, !on && computer.away && styles.away]}
		>
			<Feather name={computer.icon} size={13} color={ink} />
			<Text style={[styles.name, { color: ink }]} numberOfLines={1}>
				{computer.name}
			</Text>
			{waiting ? <View style={styles.dot} /> : null}
		</Pressable>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		row: { flexDirection: "row", gap: 6 },
		// Right under the title, and close to the team it names.
		close: { marginTop: -8, marginBottom: -6 },
		pill: {
			flexDirection: "row",
			alignItems: "center",
			gap: 6,
			minWidth: 0,
			height: 32,
			paddingHorizontal: 11,
			borderRadius: 16,
			borderWidth: 1,
			borderColor: color.border,
		},
		first: { flexShrink: 0, maxWidth: "60%" },
		second: { flexShrink: 1 },
		scrolled: { maxWidth: 180 },
		on: { backgroundColor: color.fg, borderColor: color.fg },
		away: { borderStyle: "dashed", opacity: 0.7 },
		name: { flexShrink: 1, minWidth: 0, fontSize: 12.5, fontWeight: "500" },
		dot: { width: 7, height: 7, borderRadius: 3.5, backgroundColor: color.wait, flexShrink: 0 },
	}),
);
