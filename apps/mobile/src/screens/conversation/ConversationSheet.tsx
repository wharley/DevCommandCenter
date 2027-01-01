/**
 * The `⋯` of a conversation without a project: "Transformar em projeto" and
 * "Concluir". Making it a project asks for its name in the same sheet — iOS
 * drops a modal opened while another one leaves.
 */
import { t, type ConversationFolder } from "@dcc/mobile-core";
import Feather from "@expo/vector-icons/Feather";
import { useState } from "react";
import { StyleSheet, Text, TextInput, View } from "react-native";
import { makeStyles, useTheme } from "../../theme";
import { haptic } from "../../ui/haptics";
import { PickerSheet } from "../../ui/PickerSheet";
import { Button, Mono } from "../../ui/primitives";
import { ProjectGlyph } from "../../ui/sprites";
import { GroupedList, Row } from "../../ui/surfaces";

/** The server's own limit is longer; a name past this reads badly anywhere. */
const NAME_MAX = 80;

export type ConversationStep = "menu" | "name";

export function ConversationSheet({
	step,
	running,
	folder,
	title,
	computer,
	onStep,
	onComplete,
	onMake,
}: {
	step: ConversationStep | null;
	running: boolean;
	folder: ConversationFolder | null;
	/** Names the project when the folder has no words of its own. */
	title: string;
	computer: string;
	/** Null closes it. */
	onStep: (step: ConversationStep | null) => void;
	onComplete: () => void;
	onMake: (name: string) => Promise<string | null>;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const close = () => onStep(null);
	return (
		<PickerSheet visible={step !== null} title={step === "name" ? t("noProject.projectTitle") : "Conversa"} onClose={close}>
			{step === "name" ? (
				<NameStep folder={folder} title={title} computer={computer} onMake={onMake} onDone={close} />
			) : (
				<GroupedList inset={50}>
					<Row
						onPress={running ? undefined : () => onStep("name")}
						dimmed={running}
						leading={<Feather name="folder-plus" size={20} color={color.mute} />}
						title={t("noProject.projectTitle")}
						detail={<Text style={styles.detail}>{running ? t("noProject.makeProjectWait") : "Ganha mudanças, commit, PR e regras"}</Text>}
						chevron={!running}
					/>
					<Row
						onPress={onComplete}
						leading={<Feather name="check-circle" size={20} color={color.mute} />}
						title="Concluir"
						detail={<Text style={styles.detail}>Sai da lista, aqui e no computador</Text>}
					/>
				</GroupedList>
			)}
		</PickerSheet>
	);
}

function NameStep({
	folder,
	title,
	computer,
	onMake,
	onDone,
}: {
	folder: ConversationFolder | null;
	title: string;
	computer: string;
	onMake: (name: string) => Promise<string | null>;
	onDone: () => void;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const [name, setName] = useState(() => (folder?.suggestedName?.trim() || title).slice(0, NAME_MAX));
	const [busy, setBusy] = useState(false);
	const [error, setError] = useState<string | null>(null);
	const ready = name.trim().length > 0 && !busy;
	const make = async () => {
		if (!ready) return;
		setBusy(true);
		setError(null);
		const refused = await onMake(name);
		setBusy(false);
		haptic(refused ? "warning" : "success");
		if (refused) setError(refused);
		else onDone();
	};
	return (
		<View>
			<Text style={styles.lead}>{t("noProject.projectDescription")}</Text>
			<Text style={styles.label}>{t("noProject.projectName")}</Text>
			<View style={styles.field}>
				{/* The mascot it will have: the folder picks it, and the folder stays. */}
				<ProjectGlyph seed={folder?.rootPath ?? null} size={24} />
				<TextInput
					value={name}
					onChangeText={setName}
					autoFocus
					selectTextOnFocus
					autoCorrect={false}
					autoCapitalize="none"
					editable={!busy}
					maxLength={NAME_MAX}
					returnKeyType="done"
					onSubmitEditing={() => void make()}
					style={styles.input}
					accessibilityLabel={t("noProject.projectName")}
				/>
			</View>
			{folder ? (
				<View style={styles.path}>
					<Feather name="folder" size={14} color={color.mute} />
					<Mono style={styles.pathText} numberOfLines={1}>
						{homeShort(folder.rootPath)}
					</Mono>
				</View>
			) : null}
			<Text style={styles.stays}>A pasta fica onde está: {computer}.</Text>
			{error ? (
				<View style={styles.error} accessibilityRole="alert">
					<Feather name="alert-circle" size={15} color={color.danger} style={styles.errorIcon} />
					<Text style={styles.errorText}>{error}</Text>
				</View>
			) : null}
			<Button label={t("noProject.projectConfirm")} busy={busy} disabled={!ready} style={styles.confirm} onPress={() => void make()} />
		</View>
	);
}

/** `/Users/w/.dcc/conversas/x` → `~/.dcc/conversas/x` */
function homeShort(path: string): string {
	const at = path.indexOf("/.dcc/conversas/");
	return at > 0 ? `~${path.slice(at)}` : path;
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		detail: { color: color.mute, fontSize: 13, lineHeight: 18 },
		lead: { color: color.mute, fontSize: 14, lineHeight: 20, marginHorizontal: 4, marginBottom: 16 },
		label: { color: color.fg, fontSize: 13, fontWeight: "600", marginHorizontal: 4, marginBottom: 6 },
		field: {
			flexDirection: "row",
			alignItems: "center",
			gap: 9,
			height: 48,
			paddingHorizontal: 12,
			borderRadius: 14,
			borderWidth: 1.5,
			borderColor: color.accent,
			backgroundColor: color.panel,
		},
		input: { flex: 1, minWidth: 0, height: "100%", color: color.fg, fontSize: 16, padding: 0 },
		path: {
			flexDirection: "row",
			alignItems: "center",
			gap: 8,
			height: 38,
			marginTop: 8,
			paddingHorizontal: 12,
			borderRadius: 12,
			backgroundColor: color.chip,
		},
		pathText: { flex: 1, color: color.mute, fontSize: 12 },
		stays: { color: color.mute, fontSize: 13, lineHeight: 18, marginTop: 8, marginHorizontal: 4, marginBottom: 14 },
		error: { flexDirection: "row", gap: 8, marginHorizontal: 4, marginBottom: 14 },
		errorIcon: { marginTop: 1 },
		errorText: { flex: 1, color: color.danger, fontSize: 13, lineHeight: 18 },
		confirm: { minHeight: 48, borderRadius: 14 },
	}),
);
