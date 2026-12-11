/**
 * An agent's question in the conversation, as the approved mockup draws it
 * (and the desktop's quick answers, `room_question_keys.rs`): the agent's
 * face waiting, "QA · agora", the question and its options numbered 1–n,
 * the recommended one marked. A tap answers; a question in parts takes one
 * tap per part ("1 de 2") and goes at the last. While it waits the field
 * below answers it ("Ou escreva outra resposta…"). One question at a time,
 * the oldest first, then "+N perguntas esperando".
 */
import { recommendedOption, shownOptionLabel, t, type ResidentAgent, type RoomQuestion } from "@dcc/mobile-core";
import { alpha, makeStyles, useTheme } from "@/theme";
import { haptic } from "@/ui/haptics";
import { Mono } from "@/ui/primitives";
import { ResidentMascot } from "@/ui/ResidentMascot";
import { useCallback, useState } from "react";
import { ActivityIndicator, Pressable, StyleSheet, Text, View } from "react-native";

type Answers = Array<{ question: string; answer: string }>;

/** The question on screen and the part it is at; answering moves it on. */
export function useQuestionAnswer(questions: RoomQuestion[], onAnswer: (question: RoomQuestion, answers: Answers) => void) {
	const question = questions[0] ?? null;
	const [held, setHeld] = useState<{ requestId: string; answers: string[] } | null>(null);
	const answers = held && question && held.requestId === question.requestId ? held.answers : [];
	const part = question?.questions[answers.length] ?? null;
	/** `answer` for the part on screen; the last part sends them all. */
	const give = useCallback(
		(answer: string) => {
			if (!question) return;
			const next = [...answers, answer];
			if (next.length < question.questions.length) {
				setHeld({ requestId: question.requestId, answers: next });
				return;
			}
			setHeld(null);
			onAnswer(
				question,
				question.questions.map((asked, index) => ({ question: asked.question, answer: next[index] ?? "" })),
			);
		},
		[question, answers, onAnswer],
	);
	return { question, part, step: answers.length, give };
}

export function QuestionRow({
	question,
	agent,
	step,
	more,
	busy,
	onPick,
}: {
	question: RoomQuestion;
	agent: ResidentAgent | undefined;
	step: number;
	more: number;
	busy: boolean;
	onPick: (label: string) => void;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const part = question.questions[step];
	if (!part) return null;
	const total = question.questions.length;
	const recommended = recommendedOption(part.options);
	return (
		<View style={styles.row}>
			<View style={styles.face}>
				{agent ? <ResidentMascot avatar={agent.avatar} state="needsYou" size={24} /> : null}
			</View>
			<View style={styles.body}>
				<Text style={styles.who}>
					{question.agentName || "O agente"} · agora
					{total > 1 ? ` · ${t("agents.room.question.step", { current: step + 1, total })}` : ""}
				</Text>
				{part.header ? <Mono style={styles.header}>{part.header}</Mono> : null}
				<Text style={styles.text}>{part.question}</Text>
				{part.options.length > 0 ? (
					<View style={styles.options}>
						{part.options.map((option, index) => {
							const rec = index === recommended;
							return (
								<Pressable
									key={option.label}
									onPress={() => {
										haptic("success");
										onPick(option.label);
									}}
									disabled={busy}
									accessibilityRole="button"
									accessibilityLabel={`${index + 1}. ${shownOptionLabel(option.label)}${rec ? ", recomendado" : ""}`}
									style={({ pressed }) => [styles.option, rec && styles.optionRec, pressed && { opacity: 0.7 }]}
								>
									<View style={styles.key}>
										<Mono style={styles.keyText}>{index + 1}</Mono>
									</View>
									<View style={styles.optionBody}>
										<Text style={styles.optionLabel}>{shownOptionLabel(option.label)}</Text>
										{option.description ? <Text style={styles.optionDesc}>{option.description}</Text> : null}
									</View>
									{rec ? <Text style={styles.rec}>recomendado</Text> : null}
								</Pressable>
							);
						})}
					</View>
				) : null}
				{busy ? <ActivityIndicator size="small" color={color.mute} style={styles.busy} /> : null}
				{more > 0 ? <Text style={styles.more}>{t("agents.room.question.more", { count: more })}</Text> : null}
			</View>
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		row: { flexDirection: "row", alignItems: "flex-start", gap: 10 },
		face: { width: 30, alignItems: "center", paddingTop: 2 },
		body: { flex: 1, minWidth: 0 },
		who: { color: color.mute, fontSize: 12.5, marginBottom: 2 },
		header: { color: color.mute, fontSize: 11, marginBottom: 2 },
		text: { color: color.fg, fontSize: 14.5, lineHeight: 20 },
		options: { gap: 6, marginTop: 8 },
		option: {
			flexDirection: "row",
			alignItems: "center",
			gap: 10,
			borderWidth: 1,
			borderColor: color.border,
			borderRadius: 12,
			paddingVertical: 9,
			paddingHorizontal: 12,
			backgroundColor: color.panel,
		},
		optionRec: { borderColor: alpha(color.waitFill, 0.55), backgroundColor: alpha(color.waitFill, 0.1) },
		key: {
			width: 22,
			height: 22,
			borderRadius: 7,
			borderWidth: 1,
			borderColor: color.border,
			backgroundColor: color.bg,
			alignItems: "center",
			justifyContent: "center",
		},
		keyText: { color: color.mute, fontSize: 12 },
		optionBody: { flex: 1, minWidth: 0 },
		optionLabel: { color: color.fg, fontSize: 14 },
		optionDesc: { color: color.mute, fontSize: 12, marginTop: 1 },
		rec: { color: color.wait, fontSize: 12 },
		busy: { alignSelf: "flex-start", marginTop: 8 },
		more: { color: color.wait, fontSize: 12, marginTop: 8 },
	}),
);
