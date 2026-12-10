/**
 * The delivery trail: Commit → Enviado → PR → Checks → Merge, as the
 * desktop's rail draws it. Done is green, the current step amber, a failed
 * one red, the rest a quiet ring.
 */
import type { TrailStep } from "@dcc/mobile-core";
import { makeStyles, useTheme } from "@/theme";
import Feather from "@expo/vector-icons/Feather";
import { StyleSheet, Text, View } from "react-native";

const STATE_WORDS = { done: "feito", now: "agora", failed: "falhou", todo: "a fazer" } as const;

export function DeliveryTrail({ steps }: { steps: TrailStep[] }) {
	const { color } = useTheme();
	const styles = useStyles();
	// The green line runs up to the last step that is done.
	const lastDone = steps.reduce((at, step, i) => (step.state === "done" ? i : at), -1);
	const fill = steps.length > 1 ? Math.max(lastDone, 0) / (steps.length - 1) : 0;
	return (
		<View
			style={styles.row}
			accessible
			accessibilityLabel={steps.map((s) => `${s.label}: ${STATE_WORDS[s.state]}`).join(", ")}
		>
			<View style={styles.track}>
				<View style={[styles.trackFill, { width: `${fill * 100}%` }]} />
			</View>
			{steps.map((step) => {
				const ring =
					step.state === "done" ? color.accent : step.state === "failed" ? color.danger : step.state === "now" ? color.waitFill : color.border;
				const fillColor = step.state === "done" ? color.accent : step.state === "failed" ? color.danger : color.bg;
				const strong = step.state === "now" || step.state === "failed";
				return (
					<View key={step.id} style={styles.step}>
						<View style={[styles.dot, { borderColor: ring, backgroundColor: fillColor }]}>
							{step.state === "done" ? <Feather name="check" size={12} color={color.accentInk} /> : null}
							{step.state === "failed" ? <Feather name="x" size={12} color="#ffffff" /> : null}
							{step.state === "now" ? <View style={[styles.core, { backgroundColor: color.waitFill }]} /> : null}
						</View>
						<Text
							style={[
								styles.label,
								{ color: strong ? color.fg : step.state === "done" ? color.mute : color.faint, fontWeight: strong ? "600" : "500" },
							]}
							numberOfLines={1}
						>
							{step.label}
						</Text>
					</View>
				);
			})}
		</View>
	);
}

const DOT = 24;

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		row: { flexDirection: "row", paddingTop: 2 },
		// From the first dot's center to the last one's.
		track: { position: "absolute", left: "10%", right: "10%", top: 2 + DOT / 2 - 1, height: 2, borderRadius: 1, backgroundColor: color.border },
		trackFill: { height: 2, borderRadius: 1, backgroundColor: color.accent },
		step: { flex: 1, alignItems: "center", gap: 6 },
		dot: { width: DOT, height: DOT, borderRadius: DOT / 2, borderWidth: 2, alignItems: "center", justifyContent: "center" },
		core: { width: 8, height: 8, borderRadius: 4 },
		label: { fontSize: 11 },
	}),
);
