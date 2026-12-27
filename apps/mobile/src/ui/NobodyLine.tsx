/**
 * No computer answers (`docs/mockups/celular-mac-desligado.html`): one quiet
 * line under the title with why, how old the list is and a retry. The app
 * keeps trying by itself.
 */
import Constants from "expo-constants";
import { useEffect, useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import { listAge } from "../backend/computerLists";
import type { Computers } from "../backend/types";
import { useBackend } from "../backend/session";
import { makeStyles, useTheme } from "../theme";
import { haptic } from "./haptics";
import { PlugOff } from "./MachineAway";

const ASK_EVERY_MS = 15_000;
const ANSWER_WITHIN_MS = 5_000;

/** Where the app already looks for its updates: any answer means there is internet. */
async function reachesInternet(): Promise<boolean> {
	const url = Constants.expoConfig?.updates?.url;
	if (!url) return true;
	const abort = new AbortController();
	const timer = setTimeout(() => abort.abort(), ANSWER_WITHIN_MS);
	try {
		await fetch(url, { method: "HEAD", mode: "no-cors", signal: abort.signal });
		return true;
	} catch {
		return false;
	} finally {
		clearTimeout(timer);
	}
}

/** Null until known, so the line does not change its reason under the eye. */
function useInternet(): boolean | null {
	const [internet, setInternet] = useState<boolean | null>(null);
	useEffect(() => {
		let gone = false;
		const ask = () => void reachesInternet().then((is) => !gone && setInternet(is));
		ask();
		const timer = setInterval(ask, ASK_EVERY_MS);
		return () => {
			gone = true;
			clearInterval(timer);
		};
	}, []);
	return internet;
}

/** `list`: what is below is the last read, and says of when. */
export function NobodyLine({ computers, list }: { computers: Computers; list: boolean }) {
	const { color } = useTheme();
	const styles = useStyles();
	const backend = useBackend();
	const internet = useInternet();
	if (internet === null) return null;
	const why = !internet
		? "Sem internet no celular."
		: computers.machines.length === 0
			? `${computers.home.name} fora do ar.`
			: "Nenhum computador responde.";
	const listsAt = computers.nobody?.listsAt;
	return (
		<View style={styles.line} accessibilityRole="alert">
			<View style={styles.icon}>
				<PlugOff size={14} color={color.mute} />
			</View>
			<Text style={styles.text}>
				{why}
				{list && listsAt ? ` Lista ${listAge(listsAt)}.` : ""}
			</Text>
			<Pressable
				onPress={() => {
					haptic("tap");
					backend.reconnectNow();
				}}
				hitSlop={12}
				accessibilityRole="button"
				accessibilityLabel="Tentar conectar de novo"
			>
				<Text style={styles.action}>Tentar</Text>
			</Pressable>
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		line: { flexDirection: "row", alignItems: "flex-start", gap: 8 },
		icon: { height: 20, justifyContent: "center" },
		text: { flex: 1, color: color.mute, fontSize: 14, lineHeight: 20 },
		action: { color: color.fg, fontSize: 14, lineHeight: 20, fontWeight: "600" },
	}),
);
