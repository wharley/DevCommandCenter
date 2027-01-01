/** "Isto já tem código": offered one time under the conversation, once it left code in its folder. */
import { t } from "@dcc/mobile-core";
import { StyleSheet, Text, View } from "react-native";
import { makeStyles, radius } from "../../theme";
import { ConversationGlyph } from "../../ui/ConversationGlyph";
import { Button } from "../../ui/primitives";

export function ProjectOffer({ onLater, onMake }: { onLater: () => void; onMake: () => void }) {
	const styles = useStyles();
	return (
		<View style={styles.card}>
			<View style={styles.head}>
				<ConversationGlyph size={34} icon="folder-plus" />
				<View style={styles.words}>
					<Text style={styles.title} accessibilityRole="header">
						{t("noProject.offerTitle")}
					</Text>
					<Text style={styles.detail}>{t("noProject.offerDescription")}</Text>
				</View>
			</View>
			{/* Side by side; on a narrow phone, one over the other with the main one first. */}
			<View style={styles.actions}>
				<Button label={t("noProject.offerLater")} variant="soft" style={[styles.action, styles.later]} onPress={onLater} />
				<Button label={t("noProject.projectTitle")} style={styles.action} onPress={onMake} />
			</View>
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		card: {
			padding: 14,
			gap: 13,
			borderRadius: radius.lg,
			borderWidth: 1,
			borderColor: color.border,
			backgroundColor: color.panel,
		},
		head: { flexDirection: "row", alignItems: "center", gap: 10 },
		words: { flex: 1, minWidth: 0 },
		title: { color: color.fg, fontSize: 15, lineHeight: 20, fontWeight: "600" },
		detail: { color: color.mute, fontSize: 13, lineHeight: 18 },
		actions: { flexDirection: "row", flexWrap: "wrap-reverse", gap: 10 },
		action: { flexGrow: 1, minHeight: 44, borderRadius: radius.md },
		later: { backgroundColor: color.chip, borderColor: color.chip },
	}),
);
