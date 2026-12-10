/**
 * The one card at the top of the delivery sheet: where the task is, in a
 * line, and only what the next step asks for (the commit message, the PR's
 * title, the checks that failed).
 */
import type { PullRequest, StageTone } from "@dcc/mobile-core";
import { alpha, font, makeStyles, radius, useTheme } from "@/theme";
import { haptic } from "@/ui/haptics";
import Feather from "@expo/vector-icons/Feather";
import type { ReactNode } from "react";
import { Linking, Pressable, StyleSheet, Text, TextInput, View } from "react-native";

export function StageCard({
	tone,
	eyebrow,
	headline,
	note,
	children,
}: {
	tone: StageTone;
	eyebrow: string;
	headline: string;
	note: string | null;
	children?: ReactNode;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const toneColor = tone === "danger" ? color.danger : tone === "ready" ? color.accent : color.wait;
	return (
		<View style={styles.card} accessibilityRole="summary">
			<View style={{ gap: 4 }}>
				<Text style={[styles.eyebrow, { color: toneColor }]}>{eyebrow}</Text>
				<Text style={styles.headline} accessibilityRole="header">
					{headline}
				</Text>
			</View>
			{children}
			{note ? <Text style={styles.note}>{note}</Text> : null}
		</View>
	);
}

/** The commit message (the desktop's, editable) and its optional details. */
export function CommitFields({
	message,
	onMessage,
	body,
	onBody,
}: {
	message: string;
	onMessage: (next: string) => void;
	body: string | null;
	onBody: (next: string | null) => void;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	return (
		<View style={{ gap: 8 }}>
			<Text style={styles.fieldLabel}>Mensagem do commit</Text>
			<TextInput
				value={message}
				onChangeText={onMessage}
				style={[styles.input, styles.mono]}
				autoCorrect={false}
				autoCapitalize="none"
				placeholder="Mensagem do commit"
				placeholderTextColor={color.faint}
				accessibilityLabel="Mensagem do commit"
			/>
			{body !== null ? (
				<TextInput
					value={body}
					onChangeText={onBody}
					style={[styles.input, styles.area]}
					multiline
					autoFocus
					placeholder="Detalhes (opcional)"
					placeholderTextColor={color.faint}
					accessibilityLabel="Detalhes do commit"
				/>
			) : null}
			<SmallChip
				label={body === null ? "+ Detalhes" : "Sem detalhes"}
				onPress={() => onBody(body === null ? "" : null)}
			/>
		</View>
	);
}

/** Ready for review or a draft, the title and the description. */
export function PullRequestFields({
	draft,
	onDraft,
	title,
	onTitle,
	body,
	onBody,
}: {
	draft: boolean;
	onDraft: (next: boolean) => void;
	title: string;
	onTitle: (next: string) => void;
	body: string;
	onBody: (next: string) => void;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	return (
		<View style={{ gap: 10 }}>
			<View style={styles.segments} accessibilityRole="radiogroup">
				{(
					[
						[false, "Para revisão"],
						[true, "Rascunho"],
					] as const
				).map(([value, label]) => (
					<Pressable
						key={label}
						onPress={() => {
							haptic("select");
							onDraft(value);
						}}
						accessibilityRole="radio"
						accessibilityState={{ selected: draft === value }}
						style={[styles.segment, draft === value && styles.segmentOn]}
					>
						<Text style={[styles.segmentText, draft === value && { color: color.fg }]}>{label}</Text>
					</Pressable>
				))}
			</View>
			<Text style={styles.fieldLabel}>Título</Text>
			<TextInput
				value={title}
				onChangeText={onTitle}
				style={styles.input}
				placeholder="Título do PR"
				placeholderTextColor={color.faint}
				accessibilityLabel="Título do PR"
			/>
			<TextInput
				value={body}
				onChangeText={onBody}
				style={[styles.input, styles.area]}
				multiline
				placeholder="Descrição (opcional). Sem ela, o GitHub usa os commits."
				placeholderTextColor={color.faint}
				accessibilityLabel="Descrição do PR"
			/>
		</View>
	);
}

/** The PR as a tappable line: number, title, opens in the browser. */
export function PullRequestLink({ pr }: { pr: PullRequest }) {
	const { color } = useTheme();
	const styles = useStyles();
	return (
		<Pressable
			onPress={pr.url ? () => void Linking.openURL(pr.url!) : undefined}
			disabled={!pr.url}
			accessibilityRole="link"
			accessibilityLabel={`Abrir o PR ${pr.number ?? ""} no navegador`}
			style={({ pressed }) => [styles.prLink, pressed && { opacity: 0.7 }]}
		>
			<Feather name="git-pull-request" size={15} color={color.mute} />
			{pr.number ? <Text style={[styles.mono, styles.prNumber]}>#{pr.number}</Text> : null}
			<Text style={styles.prTitle} numberOfLines={1}>
				{pr.title || "Pull request"}
			</Text>
			{pr.url ? <Feather name="arrow-up-right" size={14} color={color.mute} /> : null}
		</Pressable>
	);
}

/** The checks that failed, one line each. */
export function FailedChecks({ jobs }: { jobs: string[] }) {
	const { color } = useTheme();
	const styles = useStyles();
	if (jobs.length === 0) return null;
	return (
		<View style={{ gap: 6 }}>
			{jobs.slice(0, 5).map((job) => (
				<View key={job} style={[styles.failed, { backgroundColor: alpha(color.danger, 0.1) }]}>
					<Feather name="x-circle" size={15} color={color.danger} />
					<Text style={[styles.mono, styles.failedName]} numberOfLines={1}>
						{job}
					</Text>
					<Text style={[styles.failedWord, { color: color.danger }]}>falhou</Text>
				</View>
			))}
			{jobs.length > 5 ? <Text style={styles.note}>e mais {jobs.length - 5}</Text> : null}
		</View>
	);
}

function SmallChip({ label, onPress }: { label: string; onPress: () => void }) {
	const styles = useStyles();
	return (
		<Pressable
			onPress={() => {
				haptic("select");
				onPress();
			}}
			accessibilityRole="button"
			style={({ pressed }) => [styles.smallChip, pressed && { opacity: 0.7 }]}
		>
			<Text style={styles.smallChipText}>{label}</Text>
		</Pressable>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		card: {
			gap: 12,
			padding: 16,
			borderRadius: 22,
			backgroundColor: color.panel,
			borderWidth: StyleSheet.hairlineWidth,
			borderColor: color.border,
			shadowColor: color.shadow,
			shadowOpacity: 0.5,
			shadowRadius: 12,
			shadowOffset: { width: 0, height: 4 },
		},
		eyebrow: { fontFamily: font.mono, fontSize: 11, letterSpacing: 1.4, fontWeight: "600" },
		headline: { color: color.fg, fontSize: 20, lineHeight: 25, fontWeight: "600", letterSpacing: -0.3 },
		note: { color: color.mute, fontSize: 13, lineHeight: 18 },
		fieldLabel: { color: color.mute, fontSize: 12, marginBottom: -2 },
		input: {
			minHeight: 46,
			borderRadius: radius.md,
			borderWidth: StyleSheet.hairlineWidth,
			borderColor: color.border,
			backgroundColor: color.bg,
			color: color.fg,
			paddingHorizontal: 14,
			paddingVertical: 11,
			fontSize: 15,
		},
		area: { minHeight: 70, textAlignVertical: "top", fontSize: 14 },
		mono: { fontFamily: font.mono },
		segments: { flexDirection: "row", gap: 2, padding: 3, borderRadius: 12, backgroundColor: color.chip },
		segment: { flex: 1, height: 34, borderRadius: 9, alignItems: "center", justifyContent: "center" },
		segmentOn: { backgroundColor: color.panel, shadowColor: color.shadow, shadowOpacity: 1, shadowRadius: 3, shadowOffset: { width: 0, height: 1 } },
		segmentText: { color: color.mute, fontSize: 13, fontWeight: "600" },
		prLink: { flexDirection: "row", alignItems: "center", gap: 10, minHeight: 44, paddingHorizontal: 12, borderRadius: 14, backgroundColor: color.chip },
		prNumber: { color: color.mute, fontSize: 13 },
		prTitle: { flex: 1, color: color.fg, fontSize: 14 },
		failed: { flexDirection: "row", alignItems: "center", gap: 10, paddingHorizontal: 12, paddingVertical: 10, borderRadius: 14 },
		failedName: { flex: 1, color: color.fg, fontSize: 13 },
		failedWord: { fontSize: 12, fontWeight: "600" },
		smallChip: { alignSelf: "flex-start", height: 32, paddingHorizontal: 12, borderRadius: 16, justifyContent: "center", backgroundColor: color.chip },
		smallChipText: { color: color.fg, fontSize: 13, fontWeight: "500" },
	}),
);
