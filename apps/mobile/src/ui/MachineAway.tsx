/**
 * A paired machine the computer does not reach now
 * (`docs/mockups/celular-tarefas-na-maquina.html`): the unplugged plug, and
 * "Fora do ar" in place of a task row's time.
 */
import type { MachineReach } from "@dcc/mobile-core";
import { StyleSheet, View } from "react-native";
import Svg, { Path } from "react-native-svg";
import { makeStyles, useTheme } from "../theme";
import { Mono } from "./primitives";

/** The mockup's plug with a slash, in the line style of the other icons. */
export function PlugOff({ size = 12, color }: { size?: number; color: string }) {
	return (
		<Svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke={color} strokeWidth={1.9} strokeLinecap="round" strokeLinejoin="round" style={{ flexShrink: 0 }}>
			<Path d="M9 7V3M15 7V3M6 7h12v4a6 6 0 0 1-12 0z" />
			<Path d="M12 17v4" />
			<Path d="M3 3l18 18" />
		</Svg>
	);
}

export function isAway(reach: MachineReach | null | undefined): boolean {
	return reach === "away";
}

/** "Fora do ar" with the plug, where a row shows its time. */
export function AwayTag() {
	const { color } = useTheme();
	const styles = useStyles();
	return (
		<View style={styles.tag} accessibilityLabel="Fora do ar">
			<PlugOff size={12} color={color.mute} />
			<Mono style={styles.text} numberOfLines={1}>
				Fora do ar
			</Mono>
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		tag: { flexDirection: "row", alignItems: "center", gap: 4 },
		text: { fontSize: 11, color: color.mute },
	}),
);
