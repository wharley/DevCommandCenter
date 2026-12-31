/**
 * The code a page sent the person, on the test's card: one box per digit
 * over a single hidden field, so the system's "from Messages" suggestion and
 * a paste both work. DCC types it on the page; a send that did not get there
 * keeps what was typed.
 */
import { MIN_CODE_CHARS, plainCode, t, type TestCode } from "@dcc/mobile-core";
import { useEffect, useRef, useState } from "react";
import { ActivityIndicator, Platform, Pressable, StyleSheet, Text, TextInput, View } from "react-native";
import { font, makeStyles, useTheme } from "../../theme";
import { Button } from "../primitives";

const BOXES = 6;

export function CodeField({
	state,
	busy,
	onUse,
}: {
	state: TestCode;
	busy: boolean;
	/** Whether it got to the computer. */
	onUse: (code: string) => Promise<boolean>;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const [code, setCode] = useState("");
	const [letters, setLetters] = useState(false);
	const [focused, setFocused] = useState(false);
	const input = useRef<TextInput>(null);
	// Two taps can both run before the next render.
	const sending = useRef(false);
	useEffect(() => {
		if (state === "refused") setCode("");
	}, [state]);

	const use = async () => {
		if (sending.current || code.length < MIN_CODE_CHARS) return;
		sending.current = true;
		try {
			if (await onUse(code)) {
				setCode("");
				input.current?.blur();
			}
		} finally {
			sending.current = false;
		}
	};

	if (state === "typing") {
		return (
			<View style={styles.typing} accessibilityLiveRegion="polite">
				<ActivityIndicator size="small" color={color.wait} />
				<Text style={styles.quiet}>{t("testRun.typingCode")}</Text>
			</View>
		);
	}
	const shown = Math.max(BOXES, code.length);
	return (
		<View style={{ gap: 10 }}>
			{state === "refused" ? (
				<Text style={styles.refused} accessibilityRole="alert">
					{t("testRun.codeRefused")}
				</Text>
			) : null}
			<View>
				<View style={styles.boxes} pointerEvents="none" importantForAccessibility="no-hide-descendants" accessibilityElementsHidden>
					{Array.from({ length: shown }, (_, index) => (
						<View key={index} style={[styles.box, focused && index === Math.min(code.length, shown - 1) && styles.next]}>
							<Text style={styles.digit}>{code[index] ?? ""}</Text>
						</View>
					))}
				</View>
				<TextInput
					// The keyboard only changes with the field drawn again.
					key={letters ? "letters" : "digits"}
					ref={input}
					value={code}
					onChangeText={(text) => setCode(plainCode(text))}
					onFocus={() => setFocused(true)}
					onBlur={() => setFocused(false)}
					autoFocus={letters}
					style={styles.input}
					caretHidden
					selectionColor="transparent"
					keyboardType={letters ? "default" : "number-pad"}
					autoCapitalize="none"
					autoCorrect={false}
					spellCheck={false}
					textContentType="oneTimeCode"
					autoComplete={Platform.OS === "android" ? "sms-otp" : "one-time-code"}
					editable={!busy}
					onSubmitEditing={() => void use()}
					accessibilityLabel={t("testRun.code")}
				/>
			</View>
			<Button
				label={t("testRun.useCode")}
				variant="wait"
				busy={busy}
				disabled={code.length < MIN_CODE_CHARS}
				onPress={() => void use()}
			/>
			{letters ? null : (
				<Pressable onPress={() => setLetters(true)} hitSlop={8} accessibilityRole="button">
					<Text style={[styles.quiet, { textAlign: "center" }]}>O código tem letras</Text>
				</Pressable>
			)}
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		boxes: { flexDirection: "row", gap: 6 },
		box: {
			flex: 1,
			height: 46,
			borderRadius: 10,
			borderWidth: 1,
			borderColor: color.border,
			backgroundColor: color.bg,
			alignItems: "center",
			justifyContent: "center",
		},
		next: { borderWidth: 2, borderColor: color.wait },
		digit: { color: color.fg, fontFamily: font.mono, fontSize: 19, fontWeight: "600" },
		// Over the boxes: a long press there still offers "Colar".
		input: { ...StyleSheet.absoluteFillObject, color: "transparent", backgroundColor: "transparent", fontSize: 19 },
		typing: { flexDirection: "row", alignItems: "center", gap: 10, paddingVertical: 8 },
		quiet: { color: color.mute, fontSize: 13, flexShrink: 1 },
		refused: { color: color.danger, fontSize: 13, lineHeight: 18 },
	}),
);
