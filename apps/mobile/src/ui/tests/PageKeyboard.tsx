/**
 * The phone's keyboard for the page: a field nobody sees, and each change in
 * it goes to the page. Its text is never set from here: a key pressed before
 * such a change arrived would send again all that was typed before. What is
 * in it is not what the page's field has, only what the next change differs from.
 */
import { type PageField, type PageTouch, typingTouches } from "@dcc/mobile-core";
import { forwardRef, useEffect, useImperativeHandle, useRef, useState } from "react";
import { StyleSheet, TextInput } from "react-native";

type Kind = PageField["kind"];

export type PageKeyboardHandle = {
	/** For the field a tap landed on; null for the keyboard button. */
	open: (kind: Kind | null) => void;
	close: () => void;
};

const KEYBOARD = { text: "default", password: "default", email: "email-address", number: "number-pad", frame: "default" } as const;
/** Some Android keyboards tell of a Backspace just after it emptied the field. */
const SAME_KEY_MS = 25;

export const PageKeyboard = forwardRef<PageKeyboardHandle, { onTouch: (touch: PageTouch) => void }>(function PageKeyboard({ onTouch }, ref) {
	const input = useRef<TextInput>(null);
	// A new field for another kind of keyboard, or one that was closed.
	const [field, setField] = useState<{ kind: Kind; id: number }>({ kind: "text", id: 0 });
	const current = useRef(field);
	current.current = field;

	useImperativeHandle(ref, () => ({
		open: (wanted) => {
			const kind = wanted ?? "text";
			if (input.current?.isFocused() && current.current.kind === kind) return;
			setField((now) => ({ kind, id: now.id + 1 }));
		},
		close: () => input.current?.blur(),
	}));
	useEffect(() => {
		if (field.id > 0) input.current?.focus();
	}, [field.id]);

	return <HiddenField key={field.id} ref={input} kind={field.kind} onTouch={onTouch} />;
});

const HiddenField = forwardRef<TextInput, { kind: Kind; onTouch: (touch: PageTouch) => void }>(function HiddenField({ kind, onTouch }, ref) {
	const typed = useRef("");
	const emptied = useRef(0);
	return (
		<TextInput
			ref={ref}
			onChangeText={(text) => {
				for (const touch of typingTouches(typed.current, text)) onTouch(touch);
				typed.current = text;
				if (text === "") emptied.current = Date.now();
			}}
			onKeyPress={(event) => {
				// Nothing of ours to erase; the page's field may have something.
				if (event.nativeEvent.key !== "Backspace" || typed.current !== "") return;
				if (Date.now() - emptied.current > SAME_KEY_MS) onTouch({ type: "key", key: "Backspace" });
			}}
			onSubmitEditing={() => onTouch({ type: "key", key: "Enter" })}
			submitBehavior="submit"
			keyboardType={KEYBOARD[kind]}
			secureTextEntry={kind === "password"}
			autoCapitalize="none"
			autoCorrect={false}
			spellCheck={false}
			smartInsertDelete={false}
			autoComplete="off"
			textContentType="none"
			importantForAutofill="no"
			caretHidden
			style={styles.hidden}
			accessibilityElementsHidden
			importantForAccessibility="no-hide-descendants"
		/>
	);
});

const styles = StyleSheet.create({
	hidden: { position: "absolute", bottom: 0, left: 0, width: 1, height: 1, opacity: 0.01, padding: 0 },
});
