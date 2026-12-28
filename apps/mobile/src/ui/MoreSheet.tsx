/**
 * The composer's `+`: attach (photo, camera, file), the switches of what is
 * being sent (a new task: planejar antes, retomar após o limite) and the
 * access level. Keeps the field's
 * bar down to `+`, the model, the microphone and send.
 */
import { accessLabel, formatBytes, MAX_ATTACHMENT_BYTES, t, type AccessPolicy } from "@dcc/mobile-core";
import Feather from "@expo/vector-icons/Feather";
import { useState } from "react";
import { Modal, Pressable, StyleSheet, Switch, Text, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import type { PickSource } from "../attachments/pick";
import { makeStyles, useTheme } from "../theme";
import { AccessList, confirmThen, PolicyIcon } from "./AccessPicker";
import type { Attachments } from "./ComposerTools";
import { haptic } from "./haptics";

export type MoreToggle = { label: string; hint: string; value: boolean; onChange: (next: boolean) => void };

export type MoreAccess = {
	available: readonly AccessPolicy[];
	value: AccessPolicy | null;
	onChange: (policy: AccessPolicy) => void;
	providerLabel?: string | null;
};

const SOURCES: Array<{ source: PickSource; icon: keyof typeof Feather.glyphMap; label: string }> = [
	{ source: "library", icon: "image", label: "Fotos" },
	{ source: "camera", icon: "camera", label: "Câmera" },
	{ source: "document", icon: "file", label: "Arquivo" },
];

export function MoreButton({
	attachments,
	toggles = [],
	access,
	disabled,
}: {
	attachments: Attachments;
	toggles?: MoreToggle[];
	access?: MoreAccess;
	disabled?: boolean;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const insets = useSafeAreaInsets();
	const [open, setOpen] = useState(false);
	const [page, setPage] = useState<"main" | "access">("main");
	const full = attachments.queue.room() === 0;
	const close = () => {
		setOpen(false);
		setPage("main");
	};
	const attach = (source: PickSource) => {
		close();
		// iOS won't present the picker while this sheet is still closing.
		setTimeout(() => void attachments.pick(source), 350);
	};
	const pickAccess = (policy: AccessPolicy) => {
		if (!access) return;
		close();
		// iOS drops an alert raised while a modal is still closing.
		setTimeout(() => confirmThen(policy, access.value, access.onChange), policy === "full_access" ? 350 : 0);
	};
	return (
		<>
			<Pressable
				onPress={() => {
					haptic("tap");
					setOpen(true);
				}}
				disabled={disabled}
				hitSlop={4}
				accessibilityRole="button"
				accessibilityLabel="Anexar e opções"
				style={[styles.plus, disabled && { opacity: 0.4 }]}
			>
				<Feather name="plus" size={19} color={color.fg} />
			</Pressable>
			<Modal visible={open} transparent animationType="slide" onRequestClose={close}>
				<Pressable style={styles.scrim} onPress={close} accessibilityLabel="Fechar" />
				<View style={[styles.sheet, { paddingBottom: insets.bottom + 16 }]}>
					<View style={styles.grabber} />
					{page === "access" && access ? (
						<>
							<View style={styles.head}>
								<Pressable onPress={() => setPage("main")} hitSlop={8} accessibilityRole="button" accessibilityLabel="Voltar" style={styles.back}>
									<Feather name="chevron-left" size={22} color={color.fg} />
								</Pressable>
								<Text style={styles.title} accessibilityRole="header">
									{t("composer.approval.open")}
								</Text>
								<View style={styles.back} />
							</View>
							<AccessList available={access.available} value={access.value} onPick={pickAccess} />
						</>
					) : (
						<>
							<Text style={[styles.title, styles.titleAlone]} accessibilityRole="header">
								Anexar e opções
							</Text>
							<View style={styles.tiles}>
								{SOURCES.map((option) => (
									<Pressable
										key={option.source}
										onPress={() => attach(option.source)}
										disabled={full}
										accessibilityRole="button"
										style={({ pressed }) => [styles.tile, (pressed || full) && { opacity: full ? 0.4 : 0.75 }]}
									>
										<Feather name={option.icon} size={22} color={color.fg} />
										<Text style={styles.tileLabel}>{option.label}</Text>
									</Pressable>
								))}
							</View>
							{toggles.length > 0 || access ? (
								<View style={styles.group}>
									{toggles.map((toggle, index) => (
										<View key={toggle.label} style={[styles.row, (index > 0) && styles.rowLine]}>
											<View style={{ flex: 1, gap: 2 }}>
												<Text style={styles.rowLabel}>{toggle.label}</Text>
												<Text style={styles.rowHint}>{toggle.hint}</Text>
											</View>
											<Switch
												value={toggle.value}
												onValueChange={(next) => {
													haptic("select");
													toggle.onChange(next);
												}}
												trackColor={{ true: color.accent, false: color.border }}
												accessibilityLabel={toggle.label}
											/>
										</View>
									))}
									{access ? (
										<Pressable
											onPress={access.available.length > 0 ? () => setPage("access") : undefined}
											accessibilityRole="button"
											style={[styles.row, toggles.length > 0 && styles.rowLine]}
										>
											<PolicyIcon policy={access.value} size={16} />
											<Text style={[styles.rowLabel, { flex: 1 }]}>Acesso</Text>
											<Text style={styles.rowValue}>
												{access.available.length > 0 && access.value ? accessLabel(access.value) : t("composer.approval.managed")}
											</Text>
											{access.available.length > 0 ? <Feather name="chevron-right" size={16} color={color.mute} /> : null}
										</Pressable>
									) : null}
								</View>
							) : null}
							<Text style={styles.footnote}>
								Até {formatBytes(MAX_ATTACHMENT_BYTES)} por arquivo. Fotos são reduzidas antes de enviar.
							</Text>
						</>
					)}
				</View>
			</Modal>
		</>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		plus: { width: 36, height: 36, borderRadius: 18, alignItems: "center", justifyContent: "center", backgroundColor: color.chip },
		scrim: { flex: 1, backgroundColor: color.scrim },
		sheet: {
			backgroundColor: color.panel,
			borderTopLeftRadius: 32,
			borderTopRightRadius: 32,
			paddingHorizontal: 16,
			gap: 16,
		},
		grabber: { alignSelf: "center", width: 38, height: 5, borderRadius: 3, backgroundColor: color.border, marginTop: 8 },
		head: { flexDirection: "row", alignItems: "center", justifyContent: "space-between" },
		back: { width: 32, height: 32, alignItems: "center", justifyContent: "center" },
		title: { color: color.fg, fontSize: 17, fontWeight: "600", textAlign: "center", flex: 1 },
		// In the sheet's column there is no row to share: `flex: 1` would leave it no height.
		titleAlone: { flex: 0 },
		tiles: { flexDirection: "row", gap: 10 },
		tile: {
			flex: 1,
			height: 78,
			borderRadius: 18,
			backgroundColor: color.chip,
			alignItems: "center",
			justifyContent: "center",
			gap: 8,
		},
		tileLabel: { color: color.fg, fontSize: 13 },
		group: { borderRadius: 18, backgroundColor: color.chip },
		row: { flexDirection: "row", alignItems: "center", gap: 12, minHeight: 60, paddingHorizontal: 14, paddingVertical: 8 },
		rowLine: { borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: color.border },
		rowLabel: { color: color.fg, fontSize: 15 },
		rowHint: { color: color.mute, fontSize: 12, lineHeight: 16 },
		rowValue: { color: color.mute, fontSize: 15 },
		footnote: { color: color.mute, fontSize: 12, lineHeight: 17, paddingHorizontal: 4 },
	}),
);
