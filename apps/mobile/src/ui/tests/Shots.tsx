/** A test's pictures: small on the card, whole when tapped. */
import type { TestRun } from "@dcc/mobile-core";
import Feather from "@expo/vector-icons/Feather";
import { useEffect, useState } from "react";
import { Image, Pressable, StyleSheet, View } from "react-native";
import type { TestRunApi } from "../../backend/testRuns";
import { makeStyles, useTheme } from "../../theme";
import { haptic } from "../haptics";
import { ImageViewer, type OpenImage } from "../ImageViewer";

/** One picture (0: the video's first one) filling its place; blank until it comes, a sign when it is gone. */
export function Shot({ api, number }: { api: TestRunApi; number: number }) {
	const { color } = useTheme();
	const [uri, setUri] = useState<string | null | undefined>(undefined);
	useEffect(() => {
		let gone = false;
		void api.picture(number).then((found) => {
			if (!gone) setUri(found);
		});
		return () => {
			gone = true;
		};
	}, [api, number]);
	if (uri === undefined) return null;
	if (uri) return <Image source={{ uri }} style={shotStyle} resizeMode="cover" />;
	return (
		<View style={[StyleSheet.absoluteFill, { alignItems: "center", justifyContent: "center" }]}>
			<Feather name="image" size={18} color={color.faint} />
		</View>
	);
}

/** What a page's picture measures: DCC's test page is 1280 by 800. */
const PAGE = 1280 / 800;
/** From the top, where a page says what it is; a lower place cuts the end. */
const shotStyle = { position: "absolute", top: 0, left: 0, right: 0, aspectRatio: PAGE } as const;

const PER_ROW = 3;

export function Shots({ api, run }: { api: TestRunApi; run: TestRun }) {
	const styles = useStyles();
	const [open, setOpen] = useState<OpenImage | null>(null);
	if (run.shots === 0) return null;
	const numbers = Array.from({ length: run.shots }, (_, index) => index + 1);
	const rows: number[][] = [];
	for (let at = 0; at < numbers.length; at += PER_ROW) rows.push(numbers.slice(at, at + PER_ROW));

	const show = (number: number) => {
		const label = `Imagem ${number} de ${run.shots}`;
		haptic("tap");
		setOpen({ uri: null, label });
		void api.picture(number, true).then(async (large) => {
			const uri = large ?? (await api.picture(number));
			// Closed, or on another picture meanwhile.
			setOpen((now) => (now?.label !== label ? now : uri ? { uri, label } : null));
		});
	};
	return (
		<View style={styles.rows}>
			{rows.map((row) => (
				<View key={row[0]} style={styles.row}>
					{row.map((number) => (
						<Pressable
							key={number}
							style={[styles.shot, run.shots === 1 ? styles.alone : { aspectRatio: PAGE }]}
							onPress={() => show(number)}
							accessibilityRole="imagebutton"
							accessibilityLabel={`Ver a imagem ${number} de ${run.shots}`}
						>
							<Shot api={api} number={number} />
						</Pressable>
					))}
					{/* A last row that is not full keeps the size of the others. */}
					{rows.length > 1 ? Array.from({ length: PER_ROW - row.length }, (_, at) => <View key={`e${at}`} style={{ flex: 1 }} />) : null}
				</View>
			))}
			<ImageViewer image={open} onClose={() => setOpen(null)} />
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		rows: { gap: 8 },
		row: { flexDirection: "row", gap: 8 },
		shot: {
			flex: 1,
			borderRadius: 8,
			borderWidth: 1,
			borderColor: color.border,
			backgroundColor: color.elevated,
			overflow: "hidden",
		},
		alone: { height: 150 },
	}),
);
