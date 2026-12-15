/**
 * The pictures under an agent's answer (the desktop's
 * `room_reply_images.rs`): a row of thumbnails with their names; a tap opens
 * the picture full screen, its name on top and ✕ to close, pinch to zoom on
 * iOS. A file comes from the computer through the conversation's preview
 * route, which serves only images its prompts attached or its answers cite;
 * an `https` picture loads as itself. One that does not load says so, with
 * the link as the answer wrote it.
 */
import { isRemoteImage, t, type ReplyImage } from "@dcc/mobile-core";
import Feather from "@expo/vector-icons/Feather";
import { useEffect, useState } from "react";
import { Image, Modal, Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { useBackend } from "@/backend/session";
import { haptic } from "@/ui/haptics";
import { makeStyles, radius } from "@/theme";
import { loadPreview } from "./PromptAttachments";

const TILE_WIDTH = 104;
const TILE_HEIGHT = 76;

/** The picture's address: itself when remote, else the computer's preview; null when it did not come. */
function useImageUri(image: ReplyImage, sessionId: string): { loading: boolean; uri: string | null } {
	const backend = useBackend();
	const remote = isRemoteImage(image);
	const [state, setState] = useState<{ loading: boolean; uri: string | null }>(() =>
		remote ? { loading: false, uri: image.src } : { loading: true, uri: null },
	);
	useEffect(() => {
		if (remote) return;
		let cancelled = false;
		void loadPreview(backend, sessionId, image.src).then((uri) => {
			if (!cancelled) setState({ loading: false, uri });
		});
		return () => {
			cancelled = true;
		};
	}, [backend, sessionId, image.src, remote]);
	return state;
}

function Tile({ image, sessionId, onOpen }: { image: ReplyImage; sessionId: string; onOpen: (uri: string) => void }) {
	const styles = useStyles();
	const { loading, uri } = useImageUri(image, sessionId);
	const [failed, setFailed] = useState(false);
	if (!loading && (!uri || failed)) {
		return (
			<View style={styles.tile} accessible accessibilityLabel={`${t("agents.room.images.broken")}: ${image.label}`}>
				<View style={[styles.picture, styles.broken]}>
					<Text style={styles.brokenText}>{t("agents.room.images.broken")}</Text>
					<Text style={styles.written} numberOfLines={2} selectable>
						{image.src}
					</Text>
				</View>
			</View>
		);
	}
	return (
		<Pressable
			style={styles.tile}
			disabled={!uri}
			onPress={() => {
				if (!uri) return;
				haptic("tap");
				onOpen(uri);
			}}
			accessibilityRole="imagebutton"
			accessibilityLabel={t("conversation.attachment.openImage", { name: image.label })}
		>
			{uri ? (
				<Image source={{ uri }} style={styles.picture} resizeMode="cover" onError={() => setFailed(true)} />
			) : (
				<View style={[styles.picture, styles.placeholder]} />
			)}
			<Text style={styles.label} numberOfLines={2}>
				{image.label}
			</Text>
		</Pressable>
	);
}

export function ReplyImages({ images, sessionId }: { images: ReplyImage[]; sessionId: string }) {
	const styles = useStyles();
	const insets = useSafeAreaInsets();
	const [open, setOpen] = useState<{ uri: string; label: string } | null>(null);
	if (images.length === 0) return null;
	return (
		<View style={styles.row}>
			{images.map((image) => (
				<Tile key={image.src} image={image} sessionId={sessionId} onOpen={(uri) => setOpen({ uri, label: image.label })} />
			))}
			<Modal visible={open !== null} animationType="fade" onRequestClose={() => setOpen(null)} statusBarTranslucent>
				<View style={[styles.viewer, { paddingTop: insets.top, paddingBottom: insets.bottom }]}>
					<View style={styles.bar}>
						<Text style={styles.name} numberOfLines={1}>
							{open?.label}
						</Text>
						<Pressable
							onPress={() => setOpen(null)}
							accessibilityRole="button"
							accessibilityLabel={t("agents.info.close")}
							hitSlop={10}
							style={styles.close}
						>
							<Feather name="x" size={16} color="#fff" />
						</Pressable>
					</View>
					<ScrollView
						style={styles.zoom}
						contentContainerStyle={styles.zoomContent}
						maximumZoomScale={4}
						minimumZoomScale={1}
						centerContent
						showsHorizontalScrollIndicator={false}
						showsVerticalScrollIndicator={false}
					>
						{open ? <Image source={{ uri: open.uri }} style={styles.full} resizeMode="contain" accessibilityLabel={open.label} /> : null}
					</ScrollView>
				</View>
			</Modal>
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		row: { flexDirection: "row", flexWrap: "wrap", gap: 8, marginTop: 8 },
		tile: { width: TILE_WIDTH, gap: 4 },
		picture: { width: TILE_WIDTH, height: TILE_HEIGHT, borderRadius: radius.md, borderWidth: 1, borderColor: color.border, overflow: "hidden" },
		placeholder: { backgroundColor: color.elevated },
		broken: { borderStyle: "dashed", alignItems: "center", justifyContent: "center", padding: 6, gap: 2 },
		brokenText: { color: color.mute, fontSize: 11, textAlign: "center" },
		written: { color: color.info, fontSize: 10.5, textAlign: "center", textDecorationLine: "underline" },
		label: { color: color.mute, fontSize: 11.5 },
		viewer: { flex: 1, backgroundColor: "#000" },
		bar: { flexDirection: "row", alignItems: "center", gap: 10, paddingHorizontal: 16, paddingVertical: 10 },
		name: { flex: 1, color: "#fff", fontSize: 14 },
		close: { width: 30, height: 30, borderRadius: 15, backgroundColor: "rgba(255,255,255,0.16)", alignItems: "center", justifyContent: "center" },
		zoom: { flex: 1 },
		zoomContent: { flexGrow: 1, alignItems: "center", justifyContent: "center", padding: 10 },
		full: { width: "100%", height: "100%" },
	}),
);
