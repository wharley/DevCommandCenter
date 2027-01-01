/**
 * Nova tarefa, written where it was tapped: the home's bottom field grows in
 * place with the keyboard, over the dimmed home. Where the task goes stays in
 * sight above the text; `+` holds files, access and what rarely changes;
 * what is out of the ordinary (full access, the project's own folder) shows
 * by the send button. Tapping outside closes it and keeps the draft.
 */
import { accessLabel, applyFileMention, findActiveFileMention, t } from "@dcc/mobile-core";
import Feather from "@expo/vector-icons/Feather";
import { useEffect, useRef, useState } from "react";
import { BackHandler, Pressable, StyleSheet, Text, TextInput, useWindowDimensions, View } from "react-native";
import { KeyboardStickyView, useKeyboardState } from "react-native-keyboard-controller";
import Animated, { FadeIn, FadeInDown, FadeOut } from "react-native-reanimated";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { useBackend } from "../../backend/session";
import { alpha, makeStyles, useTheme } from "../../theme";
import { AttachmentTray, DictationStatus, MicButton } from "../../ui/ComposerTools";
import { FileMentionList } from "../../ui/FileMentionList";
import { haptic } from "../../ui/haptics";
import { ModelPill } from "../../ui/ModelSheet";
import { MoreButton } from "../../ui/MoreSheet";
import { ContextChips } from "./ContextChips";
import { ContextSheets, type ContextPicker } from "./ContextSheets";
import type { NewTaskDraft } from "./useNewTaskDraft";

/** Everything in the card but the text, so the field knows how far it may grow. */
const CARD_CHROME = 210;
const LINE = 23;

export function NewTaskComposer({ draft }: { draft: NewTaskDraft }) {
	const { color } = useTheme();
	const styles = useStyles();
	const backend = useBackend();
	const insets = useSafeAreaInsets();
	const window = useWindowDimensions();
	const keyboardHeight = useKeyboardState((keyboard) => (keyboard.isVisible ? keyboard.height : 0));
	const input = useRef<TextInput>(null);
	const [picker, setPicker] = useState<ContextPicker | null>(null);
	const [selection, setSelection] = useState({ start: draft.prompt.length, end: draft.prompt.length });
	/** Set once after a mention is inserted, to move the cursor past it. */
	const [forcedSelection, setForcedSelection] = useState<{ start: number; end: number } | undefined>();
	const { prompt, setPrompt, attachments, dictation, provider, repository, access, close } = draft;

	const closeRef = useRef(close);
	closeRef.current = close;
	useEffect(() => {
		const back = BackHandler.addEventListener("hardwareBackPress", () => {
			closeRef.current();
			return true;
		});
		return () => back.remove();
	}, []);

	const closePicker = () => {
		setPicker(null);
		// The sheet took the keyboard: once it is gone, back to writing.
		setTimeout(() => input.current?.focus(), 350);
	};

	const mention = repository ? findActiveFileMention(prompt, selection.end) : null;
	const insertMention = (path: string) => {
		if (!mention) return;
		const next = applyFileMention(prompt, mention, path);
		setPrompt(next.text);
		setForcedSelection({ start: next.cursor, end: next.cursor });
		setSelection({ start: next.cursor, end: next.cursor });
		input.current?.focus();
	};

	const free = window.height - keyboardHeight - insets.top - CARD_CHROME;
	const promptMax = Math.max(LINE * 2, Math.min(240, free));
	const listMax = Math.max(88, Math.min(200, free - LINE * 2 - 48));
	const imagesUnsupported =
		provider?.capabilities?.vision === false && attachments.items.some((item) => item.kind === "image");
	const bottom = insets.bottom + 10;

	return (
		<View style={StyleSheet.absoluteFill} accessibilityViewIsModal>
			<Animated.View entering={FadeIn.duration(180)} exiting={FadeOut.duration(140)} style={StyleSheet.absoluteFill}>
				<Pressable style={styles.scrim} onPress={close} accessibilityRole="button" accessibilityLabel="Fechar e guardar o rascunho" />
			</Animated.View>
			<KeyboardStickyView offset={{ closed: 0, opened: bottom - 8 }} style={[styles.stick, { bottom }]} pointerEvents="box-none">
				<Animated.View entering={FadeInDown.duration(220)} exiting={FadeOut.duration(120)} style={styles.stack}>
					{mention && repository ? (
						<FileMentionList
							backend={backend}
							scope={{ repositoryId: repository.id }}
							machineId={draft.machineId}
							query={mention.query}
							maxHeight={listMax}
							onPick={insertMention}
						/>
					) : null}
					<View style={styles.card}>
						{draft.catalog ? (
							<ContextChips draft={draft} onOpen={setPicker} />
						) : (
							<Pressable onPress={draft.loadError ? draft.reload : undefined} style={styles.loading} accessibilityRole="button">
								<Text style={[styles.hint, draft.loadError ? { color: color.danger } : null]}>
									{draft.loadError ? `${draft.loadError} Toque para tentar de novo.` : "Lendo os projetos do computador…"}
								</Text>
							</Pressable>
						)}
						<TextInput
							ref={input}
							autoFocus
							value={prompt}
							onChangeText={setPrompt}
							selection={forcedSelection}
							onSelectionChange={(event) => {
								setSelection(event.nativeEvent.selection);
								setForcedSelection(undefined);
							}}
							placeholder={draft.conversation ? "Pergunte ou peça qualquer coisa" : "O que vamos fazer? Use @ para citar um arquivo"}
							placeholderTextColor={color.mute}
							style={[styles.prompt, { maxHeight: promptMax }]}
							multiline
							textAlignVertical="top"
							// Requests carry identifiers and commands; autocorrect mangles them.
							autoCorrect={false}
							editable={!dictation.listening}
							accessibilityLabel="Pedido para o agente"
						/>
						<AttachmentTray attachments={attachments} />
						{imagesUnsupported ? <Text style={styles.hint}>{t("composer.attachments.imagesUnsupported")}</Text> : null}
						<DictationStatus dictation={dictation} />
						<Flags draft={draft} />
						<View style={styles.actions}>
							<MoreButton
								attachments={attachments}
								access={{ available: draft.availableAccess, value: access, onChange: draft.chooseAccess, providerLabel: provider?.label }}
								toggles={[
									{
										label: "Planejar antes de editar",
										hint: "O agente mostra o plano e espera seu OK",
										value: draft.planMode,
										onChange: draft.setPlanMode,
									},
									{
										label: "Retomar sozinho após o limite",
										hint: "Continua quando o limite do plano voltar",
										value: draft.autoResume === true,
										onChange: draft.setAutoResume,
									},
								]}
							/>
							<View style={styles.model}>
								{provider ? (
									<ModelPill
										providers={draft.place?.providers ?? []}
										pick={{ providerId: provider.id, model: draft.model, effort: null, fast: false }}
										showEffort={false}
										onPress={() => setPicker("agent")}
									/>
								) : null}
							</View>
							<MicButton dictation={dictation} />
							<Pressable
								onPress={() => {
									haptic("success");
									draft.send();
								}}
								disabled={!draft.ready}
								accessibilityRole="button"
								accessibilityLabel={draft.conversation ? "Começar a conversa" : "Criar tarefa"}
								accessibilityState={{ disabled: !draft.ready }}
								style={({ pressed }) => [styles.send, !draft.ready && { opacity: 0.4 }, pressed && { opacity: 0.8 }]}
							>
								<Feather name="arrow-up" size={20} color={color.accentInk} />
							</Pressable>
						</View>
					</View>
				</Animated.View>
			</KeyboardStickyView>
			<ContextSheets draft={draft} picker={picker} onClose={closePicker} />
		</View>
	);
}

/** What this task does out of the ordinary, said before it is sent. */
function Flags({ draft }: { draft: NewTaskDraft }) {
	const { color } = useTheme();
	const styles = useStyles();
	const flags = [
		draft.placeAway ? `${draft.computerName} está fora do ar` : null,
		draft.access === "full_access" ? accessLabel("full_access") : null,
		draft.worktree || draft.conversation ? null : "Edita direto a pasta do projeto",
	].filter((flag) => flag !== null);
	if (flags.length === 0 && !draft.planMode) return null;
	return (
		<View style={styles.flags}>
			{flags.map((flag) => (
				<Text key={flag} style={styles.flag}>
					{flag}
				</Text>
			))}
			{draft.planMode ? <Text style={[styles.flag, { color: color.mute, backgroundColor: color.chip }]}>Planeja antes de editar</Text> : null}
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		scrim: { flex: 1, backgroundColor: color.scrim },
		stick: { position: "absolute", left: 8, right: 8 },
		stack: { gap: 8 },
		card: {
			borderRadius: 26,
			padding: 10,
			gap: 10,
			backgroundColor: color.panel,
			borderWidth: StyleSheet.hairlineWidth,
			borderColor: color.border,
			shadowColor: color.shadow,
			shadowOpacity: 1,
			shadowRadius: 24,
			shadowOffset: { width: 0, height: 10 },
		},
		loading: { minHeight: 36, justifyContent: "center" },
		hint: { color: color.mute, fontSize: 13, lineHeight: 18, paddingHorizontal: 6 },
		prompt: {
			minHeight: LINE * 2,
			color: color.fg,
			fontSize: 16,
			lineHeight: LINE,
			paddingHorizontal: 6,
			paddingTop: 0,
			paddingBottom: 0,
		},
		flags: { flexDirection: "row", flexWrap: "wrap", gap: 6, paddingHorizontal: 4 },
		flag: {
			color: color.wait,
			backgroundColor: alpha(color.waitFill, 0.13),
			fontSize: 12,
			lineHeight: 17,
			paddingHorizontal: 8,
			paddingVertical: 3,
			borderRadius: 8,
			overflow: "hidden",
		},
		actions: { flexDirection: "row", alignItems: "center", gap: 8 },
		model: { flex: 1, minWidth: 0, flexDirection: "row" },
		send: { width: 40, height: 40, borderRadius: 20, alignItems: "center", justifyContent: "center", backgroundColor: color.accent },
	}),
);
