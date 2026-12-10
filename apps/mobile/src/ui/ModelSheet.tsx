/**
 * Agent, model and effort in one sheet (after Synara's): a rail of agents
 * on the left (Favoritos first, an agent the desktop has off dimmed), the
 * models of the one in view with search and a star each, and the effort the
 * model takes at the bottom with ⚡ for a native fast mode. `ModelPill` is the
 * composer's button that names the pick ("Opus 5.5 Alto").
 */
import {
	clampEffort,
	effortLabel,
	effortLevels,
	providerUnavailableReason,
	type CatalogModel,
	type CatalogProvider,
} from "@dcc/mobile-core";
import Feather from "@expo/vector-icons/Feather";
import { useEffect, useMemo, useState } from "react";
import { Modal, Pressable, ScrollView, StyleSheet, Text, TextInput, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { favoriteKey, useModelFavorites } from "../backend/modelFavorites";
import { makeStyles, useTheme } from "../theme";
import { haptic } from "./haptics";
import { AgentMascot } from "./sprites";

export type ModelPick = {
	providerId: string;
	model: string | null;
	/** `null`: the model's default ("medium", clamped). */
	effort: string | null;
	fast: boolean;
};

const FAVORITES = "__favorites";

export function modelOf(providers: CatalogProvider[], pick: ModelPick | null): CatalogModel | null {
	const provider = providers.find((p) => p.id === pick?.providerId);
	return provider?.models.find((m) => m.id === pick?.model) ?? null;
}

export function fastAvailable(provider: CatalogProvider | null | undefined): boolean {
	return provider?.capabilities?.fastModeSupport === "native";
}

export function ModelPill({
	providers,
	pick,
	fallbackLabel,
	showEffort = true,
	disabled,
	onPress,
}: {
	providers: CatalogProvider[];
	pick: ModelPick | null;
	/** What the session reports when the catalog has not named the model. */
	fallbackLabel?: string | null;
	showEffort?: boolean;
	disabled?: boolean;
	onPress: () => void;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const model = modelOf(providers, pick);
	const label = model?.label ?? fallbackLabel ?? providers.find((p) => p.id === pick?.providerId)?.label ?? "Agente";
	const effort = showEffort && pick ? effortLabel(clampEffort(pick.effort, effortLevels(model))) : null;
	return (
		<Pressable
			onPress={() => {
				haptic("select");
				onPress();
			}}
			disabled={disabled}
			accessibilityRole="button"
			accessibilityLabel={`Agente e modelo: ${label}${effort ? `, esforço ${effort}` : ""}. Trocar`}
			style={({ pressed }) => [styles.pill, (pressed || disabled) && { opacity: disabled ? 0.45 : 0.75 }]}
		>
			<AgentMascot provider={pick?.providerId} model={pick?.model} state="idle" size={20} />
			<Text style={styles.pillText} numberOfLines={1}>
				{label}
				{effort ? <Text style={{ color: color.mute, fontWeight: "500" }}> {effort}</Text> : null}
			</Text>
			{pick?.fast ? <Feather name="zap" size={12} color={color.info} /> : null}
		</Pressable>
	);
}

export function ModelSheet({
	visible,
	providers,
	value,
	onChange,
	onClose,
	lockProvider = false,
	showEffort = true,
}: {
	visible: boolean;
	providers: CatalogProvider[];
	value: ModelPick | null;
	onChange: (next: ModelPick) => void;
	onClose: () => void;
	/** A conversation changes model and effort, never its agent. */
	lockProvider?: boolean;
	/** Off when the desktop does not take an effort for this action yet. */
	showEffort?: boolean;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const insets = useSafeAreaInsets();
	const { favorites, toggle } = useModelFavorites();
	const [view, setView] = useState<string>(value?.providerId ?? FAVORITES);
	const [query, setQuery] = useState("");
	useEffect(() => {
		if (visible) {
			setView(value?.providerId ?? providers[0]?.id ?? FAVORITES);
			setQuery("");
		}
	}, [visible]); // eslint-disable-line react-hooks/exhaustive-deps

	const rail = lockProvider ? providers.filter((p) => p.id === value?.providerId) : providers;
	const viewing = providers.find((p) => p.id === view) ?? null;
	const rows = useMemo(() => {
		const all =
			view === FAVORITES
				? rail.flatMap((p) =>
						p.models.filter((m) => favorites.includes(favoriteKey(p.id, m.id))).map((m) => ({ provider: p, model: m })),
					)
				: (viewing?.models ?? []).map((m) => ({ provider: viewing!, model: m }));
		const needle = query.trim().toLowerCase();
		return needle ? all.filter(({ model }) => model.label.toLowerCase().includes(needle) || model.id.includes(needle)) : all;
	}, [view, rail, viewing, favorites, query]);
	const reason = viewing ? providerUnavailableReason(viewing) : null;

	const current = providers.find((p) => p.id === value?.providerId) ?? null;
	const model = modelOf(providers, value);
	const levels = effortLevels(model);
	const effort = value ? clampEffort(value.effort, levels) : null;

	const pickModel = (provider: CatalogProvider, m: CatalogModel) => {
		haptic("select");
		const keepEffort = value?.providerId === provider.id ? value.effort : null;
		onChange({ providerId: provider.id, model: m.id, effort: keepEffort, fast: fastAvailable(provider) ? !!value?.fast : false });
	};
	const pickProvider = (provider: CatalogProvider) => {
		haptic("select");
		setView(provider.id);
		setQuery("");
	};

	return (
		<Modal visible={visible} transparent animationType="slide" onRequestClose={onClose}>
			<Pressable style={styles.scrim} onPress={onClose} accessibilityLabel="Fechar" />
			<View style={[styles.sheet, { paddingBottom: Math.max(insets.bottom, 12) }]}>
				<View style={styles.grabber} />
				<View style={styles.body}>
					<ScrollView style={styles.rail} contentContainerStyle={styles.railContent} showsVerticalScrollIndicator={false}>
						{lockProvider ? null : (
							<RailButton label="Favoritos" selected={view === FAVORITES} onPress={() => setView(FAVORITES)}>
								<Feather name="star" size={22} color={color.waitFill} />
							</RailButton>
						)}
						{rail.map((p) => (
							<RailButton
								key={p.id}
								label={p.label}
								selected={view === p.id}
								off={!!providerUnavailableReason(p)}
								onPress={() => pickProvider(p)}
							>
								<AgentMascot provider={p.id} state="idle" size={28} />
							</RailButton>
						))}
					</ScrollView>
					<View style={styles.main}>
						<Text style={styles.title} accessibilityRole="header" numberOfLines={1}>
							{view === FAVORITES ? "Favoritos" : (viewing?.label ?? "Agente")}
						</Text>
						<Text style={styles.subtitle} numberOfLines={2}>
							{view === FAVORITES
								? "Os modelos que você marcou, de qualquer agente"
								: (reason ?? `${viewing?.models.length ?? 0} ${viewing?.models.length === 1 ? "modelo" : "modelos"}`)}
						</Text>
						{(view === FAVORITES ? rows.length : (viewing?.models.length ?? 0)) > 5 || query ? (
							<View style={styles.search}>
								<Feather name="search" size={15} color={color.mute} />
								<TextInput
									value={query}
									onChangeText={setQuery}
									placeholder="Buscar modelo"
									placeholderTextColor={color.faint}
									style={styles.searchInput}
									autoCorrect={false}
									autoCapitalize="none"
									accessibilityLabel="Buscar modelo"
								/>
							</View>
						) : null}
						<ScrollView style={{ flex: 1 }} contentContainerStyle={{ gap: 2, paddingVertical: 8 }} keyboardShouldPersistTaps="handled">
							{rows.map(({ provider, model: m }) => {
								const chosen = value?.providerId === provider.id && value?.model === m.id;
								const starred = favorites.includes(favoriteKey(provider.id, m.id));
								const off = !!providerUnavailableReason(provider);
								return (
									<View key={`${provider.id}:${m.id}`} style={[styles.row, chosen && { backgroundColor: color.elevated }]}>
										<Pressable
											onPress={() => pickModel(provider, m)}
											disabled={off}
											accessibilityRole="radio"
											accessibilityState={{ selected: chosen, disabled: off }}
											style={[styles.rowMain, off && { opacity: 0.45 }]}
										>
											<Text style={[styles.rowLabel, chosen && { fontWeight: "600" }]} numberOfLines={1}>
												{m.label}
												{view === FAVORITES ? <Text style={styles.rowHint}> · {provider.label}</Text> : null}
											</Text>
											{m.recommended ? <Text style={styles.rowHint}>recomendado</Text> : null}
										</Pressable>
										<Pressable
											onPress={() => {
												haptic("select");
												toggle(favoriteKey(provider.id, m.id));
											}}
											hitSlop={8}
											accessibilityRole="button"
											accessibilityLabel={starred ? `Tirar ${m.label} dos favoritos` : `Marcar ${m.label} como favorito`}
											style={styles.star}
										>
											<Feather name="star" size={18} color={starred ? color.waitFill : color.faint} />
										</Pressable>
									</View>
								);
							})}
							{rows.length === 0 ? (
								<Text style={styles.empty}>
									{view === FAVORITES ? "Toque na estrela de um modelo para ele aparecer aqui." : query ? "Nenhum modelo com esse nome." : reason ? "Resolva no computador para usar este agente." : "Sem modelos."}
								</Text>
							) : null}
						</ScrollView>
					</View>
				</View>
				{showEffort && value && effort ? (
					<EffortBar
						levels={levels}
						value={effort}
						fast={value.fast}
						fastOffered={fastAvailable(current)}
						onChange={(next) => onChange({ ...value, effort: next })}
						onFast={() => onChange({ ...value, fast: !value.fast })}
						onReset={() => onChange({ ...value, effort: null, fast: false })}
					/>
				) : null}
			</View>
		</Modal>
	);
}

function RailButton({
	label,
	selected,
	off,
	onPress,
	children,
}: {
	label: string;
	selected: boolean;
	off?: boolean;
	onPress: () => void;
	children: React.ReactNode;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	return (
		<Pressable
			onPress={onPress}
			accessibilityRole="tab"
			accessibilityState={{ selected }}
			accessibilityLabel={off ? `${label}, desligado no computador` : label}
			style={[styles.railButton, selected && { borderColor: color.fg }, off && { opacity: 0.45 }]}
		>
			{children}
			{off ? <View style={[styles.offDot, { backgroundColor: color.danger, borderColor: color.panel }]} /> : null}
		</Pressable>
	);
}

function EffortBar({
	levels,
	value,
	fast,
	fastOffered,
	onChange,
	onFast,
	onReset,
}: {
	levels: string[];
	value: string;
	fast: boolean;
	fastOffered: boolean;
	onChange: (level: string) => void;
	onFast: () => void;
	onReset: () => void;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const index = Math.max(0, levels.indexOf(value));
	const fill = `${((index + 0.5) / levels.length) * 100}%` as const;
	return (
		<View style={styles.effort}>
			<View style={styles.effortHead}>
				{fastOffered ? (
					<Pressable
						onPress={() => {
							haptic("select");
							onFast();
						}}
						accessibilityRole="switch"
						accessibilityState={{ checked: fast }}
						accessibilityLabel="Modo rápido"
						style={[styles.roundTool, { backgroundColor: fast ? color.info : color.chip }]}
					>
						<Feather name="zap" size={17} color={fast ? "#ffffff" : color.info} />
					</Pressable>
				) : (
					<View style={styles.roundTool} />
				)}
				<Text style={[styles.effortLabel, { color: color.info }]}>
					Esforço · {effortLabel(value)}
					{fast ? " · rápido" : ""}
				</Text>
				<Pressable onPress={onReset} accessibilityRole="button" accessibilityLabel="Voltar ao padrão do modelo" style={styles.roundTool}>
					<Feather name="rotate-ccw" size={17} color={color.mute} />
				</Pressable>
			</View>
			<View style={styles.track}>
				<View style={[styles.trackFill, { width: fill, backgroundColor: color.info }]} />
				{levels.map((level, i) => (
					<Pressable
						key={level}
						onPress={() => {
							haptic("select");
							onChange(level);
						}}
						accessibilityRole="adjustable"
						accessibilityLabel={`Esforço ${effortLabel(level)}`}
						accessibilityState={{ selected: i === index }}
						style={styles.stop}
					>
						{i === index ? (
							<View style={styles.knob} />
						) : (
							<View style={[styles.dot, { backgroundColor: i < index ? "rgba(255,255,255,0.85)" : color.mute }]} />
						)}
					</Pressable>
				))}
			</View>
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		pill: {
			flexDirection: "row",
			alignItems: "center",
			gap: 6,
			height: 36,
			maxWidth: 210,
			paddingLeft: 8,
			paddingRight: 12,
			borderRadius: 18,
			backgroundColor: color.chip,
		},
		pillText: { color: color.fg, fontSize: 14, fontWeight: "600", flexShrink: 1 },
		scrim: { flex: 1, backgroundColor: color.scrim },
		sheet: {
			height: "76%",
			backgroundColor: color.panel,
			borderTopLeftRadius: 32,
			borderTopRightRadius: 32,
			overflow: "hidden",
		},
		grabber: { alignSelf: "center", width: 38, height: 5, borderRadius: 3, backgroundColor: color.border, marginTop: 8 },
		body: { flex: 1, flexDirection: "row" },
		rail: { width: 76, flexGrow: 0, borderRightWidth: StyleSheet.hairlineWidth, borderRightColor: color.border },
		railContent: { alignItems: "center", gap: 10, paddingVertical: 14 },
		railButton: {
			width: 52,
			height: 52,
			borderRadius: 16,
			borderWidth: 2,
			borderColor: "transparent",
			backgroundColor: color.chip,
			alignItems: "center",
			justifyContent: "center",
		},
		offDot: { position: "absolute", right: -3, top: -3, width: 12, height: 12, borderRadius: 6, borderWidth: 2 },
		main: { flex: 1, minWidth: 0, paddingTop: 14, paddingHorizontal: 14 },
		title: { color: color.fg, fontSize: 26, lineHeight: 31, fontWeight: "700", letterSpacing: -0.5 },
		subtitle: { color: color.mute, fontSize: 13, marginTop: 2 },
		search: {
			marginTop: 12,
			height: 40,
			borderRadius: 20,
			backgroundColor: color.chip,
			flexDirection: "row",
			alignItems: "center",
			gap: 8,
			paddingHorizontal: 14,
		},
		searchInput: { flex: 1, color: color.fg, fontSize: 15, paddingVertical: 0 },
		row: { flexDirection: "row", alignItems: "center", minHeight: 50, borderRadius: 14, paddingLeft: 12 },
		rowMain: { flex: 1, minWidth: 0, paddingVertical: 8 },
		rowLabel: { color: color.fg, fontSize: 16 },
		rowHint: { color: color.mute, fontSize: 12, fontWeight: "400" },
		star: { width: 44, height: 44, alignItems: "center", justifyContent: "center" },
		empty: { color: color.mute, fontSize: 13, lineHeight: 18, paddingVertical: 12 },
		effort: { borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: color.border, paddingHorizontal: 18, paddingTop: 12, gap: 12 },
		effortHead: { flexDirection: "row", alignItems: "center" },
		effortLabel: { flex: 1, textAlign: "center", fontSize: 16, fontWeight: "600" },
		roundTool: { width: 40, height: 40, borderRadius: 20, alignItems: "center", justifyContent: "center" },
		track: { height: 44, borderRadius: 22, backgroundColor: color.chip, flexDirection: "row", overflow: "hidden" },
		trackFill: { position: "absolute", left: 0, top: 0, bottom: 0, borderRadius: 22 },
		stop: { flex: 1, alignItems: "center", justifyContent: "center" },
		knob: {
			width: 40,
			height: 40,
			borderRadius: 20,
			backgroundColor: "#ffffff",
			shadowColor: "#000",
			shadowOpacity: 0.25,
			shadowRadius: 4,
			shadowOffset: { width: 0, height: 2 },
			elevation: 3,
		},
		dot: { width: 6, height: 6, borderRadius: 3 },
	}),
);
