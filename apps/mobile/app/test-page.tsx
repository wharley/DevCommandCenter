/**
 * The page of a test that waits for the person, live from the machine it
 * runs on: they solve what only they can (a CAPTCHA, a sign-in) and hand it
 * back with "Pronto, continuar". It closes by itself when the test goes on.
 */
import { type PageAnswer, type PageField, pageLift, type PageOption, type Size } from "@dcc/mobile-core";
import { useBackend } from "@/backend/session";
import { useTestPage } from "@/backend/testPage";
import { isTestGone, TestRunApi } from "@/backend/testRuns";
import { errorMessage } from "@/backend/types";
import { makeStyles, useTheme } from "@/theme";
import { GlassButton } from "@/ui/glass";
import { haptic } from "@/ui/haptics";
import { PickerSheet } from "@/ui/PickerSheet";
import { Button, Mono } from "@/ui/primitives";
import { GroupedList, Row } from "@/ui/surfaces";
import { PageKeyboard, type PageKeyboardHandle } from "@/ui/tests/PageKeyboard";
import { PageView } from "@/ui/tests/PageView";
import Feather from "@expo/vector-icons/Feather";
import { router, useIsFocused, useLocalSearchParams } from "expo-router";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ActivityIndicator, Pressable, StyleSheet, Text, View } from "react-native";
import { useKeyboardState } from "react-native-keyboard-controller";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import Svg, { Path, Rect } from "react-native-svg";

export default function TestPageScreen() {
	const { session, test } = useLocalSearchParams<{ session: string; test: string }>();
	const sessionId = String(session ?? "");
	const testId = String(test ?? "");
	const backend = useBackend();
	const insets = useSafeAreaInsets();
	const { color } = useTheme();
	const styles = useStyles();
	const api = useMemo(() => new TestRunApi(backend, sessionId, testId), [backend, sessionId, testId]);
	const [size, setSize] = useState<Size | null>(null);
	const [field, setField] = useState<PageField | null>(null);
	const [list, setList] = useState<{ options: PageOption[]; selected: number } | null>(null);
	const [busy, setBusy] = useState(false);
	const [error, setError] = useState<string | null>(null);
	const keyboard = useRef<PageKeyboardHandle>(null);
	const typing = useKeyboardState((state) => state.isVisible);
	const height = useKeyboardState((state) => state.height);
	const covered = typing ? Math.max(0, height - insets.bottom) : 0;

	const answered = useCallback((answer: PageAnswer) => {
		if (answer.select) {
			keyboard.current?.close();
			setList(answer.select);
		} else if (answer.field !== undefined) {
			setField(answer.field);
			if (!answer.field) keyboard.current?.close();
			// A frame of another site does not say whether it is a field.
			else if (answer.field.kind !== "frame") keyboard.current?.open(answer.field.kind);
		}
	}, []);
	// Behind another screen it neither follows the page nor goes back: that would close the other one.
	const seen = useIsFocused();
	const page = useTestPage(backend, sessionId, testId, seen ? size : null, answered);

	const left = useRef(false);
	const leave = useCallback(() => {
		if (left.current) return;
		left.current = true;
		if (router.canGoBack()) router.back();
		else router.replace("/");
	}, []);
	useEffect(() => {
		if (page.over && seen) leave();
	}, [page.over, seen, leave]);

	const done = async () => {
		setBusy(true);
		setError(null);
		try {
			await api.answer("done");
			haptic("success");
			leave();
		} catch (cause) {
			if (isTestGone(cause)) leave();
			else setError(errorMessage(cause, "Não deu para responder. Tente de novo."));
		} finally {
			setBusy(false);
		}
	};

	const lift = size && page.picture && field && covered > 0 ? pageLift(field.bottom, size, covered, page.picture) : 0;
	const said =
		error ??
		(page.problem === "closed"
			? "A página do teste fechou na máquina. Volte e responda pelo cartão."
			: page.problem === "offline"
				? "Sem conexão com a máquina. Tentando de novo…"
				: null);

	return (
		<View style={styles.root}>
			<View style={[styles.header, { paddingTop: insets.top + 6 }]}>
				<GlassButton icon="chevron-left" accessibilityLabel="Voltar à conversa" onPress={leave} />
				<View style={{ flex: 1, minWidth: 0, gap: 2 }}>
					<Text style={styles.title} numberOfLines={1} accessibilityRole="header">
						Página do teste
					</Text>
					<Mono style={styles.address} numberOfLines={1} ellipsizeMode="middle">
						{page.look?.address || " "}
					</Mono>
				</View>
				{page.look?.loading ? (
					<ActivityIndicator size="small" color={color.mute} style={styles.sign} />
				) : page.look?.secure ? (
					<Feather name="lock" size={16} color={color.fg} style={styles.sign} accessibilityLabel="Conexão segura" />
				) : null}
			</View>
			<View
				style={styles.page}
				onLayout={(event) => {
					const { width: w, height: h } = event.nativeEvent.layout;
					const next = { width: Math.round(w), height: Math.round(h) };
					setSize((now) => (now?.width === next.width && now.height === next.height ? now : next));
				}}
			>
				{size && page.picture ? (
					<PageView
						picture={page.picture}
						size={size}
						lift={lift}
						onDrawn={page.drawn}
						onTap={(at) => page.touch({ type: "tap", ...at })}
						onScroll={(at, dx, dy) => page.touch({ type: "scroll", ...at, dx, dy })}
					/>
				) : page.problem ? null : (
					<View style={styles.opening}>
						<ActivityIndicator color="#5b6472" />
						<Text style={styles.openingText}>Abrindo a página…</Text>
					</View>
				)}
			</View>
			<View style={[styles.footer, { paddingBottom: insets.bottom + 10, transform: [{ translateY: -covered }] }]}>
				<View style={styles.actions}>
					<Pressable
						onPress={() => (typing ? keyboard.current?.close() : keyboard.current?.open(field?.kind ?? null))}
						disabled={!page.picture}
						accessibilityRole="button"
						accessibilityLabel={typing ? "Fechar o teclado" : "Abrir o teclado"}
						style={({ pressed }) => [styles.keys, { opacity: !page.picture ? 0.5 : pressed ? 0.7 : 1 }]}
					>
						<KeyboardIcon color={typing ? color.wait : color.fg} />
					</Pressable>
					<Button label="Pronto, continuar" variant="wait" busy={busy} style={{ flex: 1 }} onPress={() => void done()} />
				</View>
				{/* One place for both: a footer that grew would resize the page. */}
				<Text style={[styles.waits, said ? { color: error ? color.danger : color.wait } : null]} accessibilityLiveRegion="polite">
					{said ?? "O agente espera enquanto você mexe."}
				</Text>
			</View>
			<PageKeyboard ref={keyboard} onTouch={page.touch} />
			<PickerSheet visible={list !== null} title="Escolha uma opção" onClose={() => setList(null)}>
				<GroupedList>
					{(list?.options ?? []).map((option) => (
						<Row
							key={option.index}
							title={option.label}
							dimmed={option.disabled}
							trailing={option.index === list?.selected ? <Feather name="check" size={16} color={color.accent} /> : null}
							onPress={
								option.disabled
									? undefined
									: () => {
											haptic("select");
											setList(null);
											page.touch({ type: "choose", index: option.index });
										}
							}
						/>
					))}
				</GroupedList>
			</PickerSheet>
		</View>
	);
}

function KeyboardIcon({ color }: { color: string }) {
	return (
		<Svg width={20} height={20} viewBox="0 0 16 16" fill="none" stroke={color} strokeWidth={1.3} strokeLinecap="round">
			<Rect x={1.5} y={4} width={13} height={8.5} rx={1.5} />
			<Path d="M4 6.8h.01M7 6.8h.01M10 6.8h.01M12 6.8h.01M5 9.8h6" />
		</Svg>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		root: { flex: 1, backgroundColor: color.bg, overflow: "hidden" },
		header: { flexDirection: "row", alignItems: "center", gap: 10, paddingHorizontal: 16, paddingBottom: 10, backgroundColor: color.bg },
		title: { color: color.fg, fontSize: 16, fontWeight: "700", letterSpacing: -0.2 },
		address: { color: color.mute, fontSize: 12 },
		sign: { width: 24, textAlign: "center" },
		// A page paints its own colors; before it does, browsers are white.
		page: { flex: 1, backgroundColor: "#fff", overflow: "hidden" },
		opening: { flex: 1, alignItems: "center", justifyContent: "center", gap: 10 },
		openingText: { color: "#5b6472", fontSize: 13 },
		footer: { paddingHorizontal: 16, paddingTop: 12, gap: 10, backgroundColor: color.bg },
		actions: { flexDirection: "row", gap: 9 },
		keys: { width: 48, borderRadius: 12, backgroundColor: color.chip, alignItems: "center", justifyContent: "center" },
		waits: { color: color.mute, fontSize: 12, lineHeight: 17, textAlign: "center" },
	}),
);
