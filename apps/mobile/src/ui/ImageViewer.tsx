/** A picture full screen: its name on top, ✕ to close, pinch to zoom on iOS. */
import { t } from "@dcc/mobile-core";
import Feather from "@expo/vector-icons/Feather";
import { ActivityIndicator, Image, Modal, Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

/** `uri` null while the picture is on its way. */
export type OpenImage = { uri: string | null; label: string };

export function ImageViewer({ image, onClose }: { image: OpenImage | null; onClose: () => void }) {
	const insets = useSafeAreaInsets();
	return (
		<Modal visible={image !== null} animationType="fade" onRequestClose={onClose} statusBarTranslucent>
			<View style={[styles.viewer, { paddingTop: insets.top, paddingBottom: insets.bottom }]}>
				<View style={styles.bar}>
					<Text style={styles.name} numberOfLines={1}>
						{image?.label}
					</Text>
					<Pressable
						onPress={onClose}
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
					{image?.uri ? (
						<Image source={{ uri: image.uri }} style={styles.full} resizeMode="contain" accessibilityLabel={image.label} />
					) : (
						<ActivityIndicator color="#fff" />
					)}
				</ScrollView>
			</View>
		</Modal>
	);
}

const styles = StyleSheet.create({
	viewer: { flex: 1, backgroundColor: "#000" },
	bar: { flexDirection: "row", alignItems: "center", gap: 10, paddingHorizontal: 16, paddingVertical: 10 },
	name: { flex: 1, color: "#fff", fontSize: 14 },
	close: { width: 30, height: 30, borderRadius: 15, backgroundColor: "rgba(255,255,255,0.16)", alignItems: "center", justifyContent: "center" },
	zoom: { flex: 1 },
	zoomContent: { flexGrow: 1, alignItems: "center", justifyContent: "center", padding: 10 },
	full: { width: "100%", height: "100%" },
});
