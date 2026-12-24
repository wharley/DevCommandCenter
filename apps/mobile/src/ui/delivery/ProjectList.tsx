/**
 * The projects of a multi-project task, on top of the delivery sheet: where
 * each one's delivery stands. The one tapped is what the sheet delivers.
 */
import { projectLine, type ProjectRead, type ProjectTone, type TaskProject } from "@dcc/mobile-core";
import { font, makeStyles, useTheme } from "@/theme";
import { haptic } from "@/ui/haptics";
import { ProjectGlyph } from "@/ui/sprites";
import { Pressable, StyleSheet, Text, View } from "react-native";

export function ProjectList({
	projects,
	reads,
	shown,
	disabled,
	onShow,
}: {
	projects: TaskProject[];
	reads: Record<string, ProjectRead | undefined>;
	shown: string;
	disabled: boolean;
	onShow: (workspaceId: string) => void;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const tone: Record<ProjectTone, string> = { step: color.wait, danger: color.danger, ready: color.accent, quiet: color.mute };
	return (
		<View style={styles.card} accessibilityRole="tablist">
			{projects.map((project) => {
				const read = reads[project.workspaceId];
				const line = read ? projectLine(read) : null;
				const selected = project.workspaceId === shown;
				return (
					<Pressable
						key={project.workspaceId}
						disabled={disabled}
						accessibilityRole="tab"
						accessibilityState={{ selected, disabled }}
						accessibilityLabel={`${project.name}. ${line?.text ?? "Lendo"}`}
						onPress={() => {
							haptic("tap");
							onShow(project.workspaceId);
						}}
						style={[styles.row, selected && styles.rowOn]}
					>
						<ProjectGlyph icon={project.icon} color={project.color} seed={project.rootPath} size={28} />
						<View style={styles.texts}>
							<Text style={styles.name} numberOfLines={1}>
								{project.name}
							</Text>
							<Text style={[styles.state, { color: line ? tone[line.tone] : color.mute }]} numberOfLines={1}>
								{line?.text ?? "Lendo…"}
							</Text>
						</View>
						{line && (line.additions > 0 || line.deletions > 0) ? (
							<Text style={styles.counts}>
								<Text style={{ color: color.accent }}>+{line.additions}</Text> <Text style={{ color: color.danger }}>−{line.deletions}</Text>
							</Text>
						) : null}
					</Pressable>
				);
			})}
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		card: { gap: 2, padding: 6, borderRadius: 22, backgroundColor: color.panel, borderWidth: StyleSheet.hairlineWidth, borderColor: color.border },
		row: { flexDirection: "row", alignItems: "center", gap: 10, minHeight: 52, paddingHorizontal: 10, paddingVertical: 8, borderRadius: 16 },
		rowOn: { backgroundColor: color.chip },
		texts: { flex: 1, minWidth: 0, gap: 1 },
		name: { color: color.fg, fontSize: 15, fontWeight: "600" },
		state: { fontSize: 13 },
		counts: { fontFamily: font.mono, fontSize: 12 },
	}),
);
