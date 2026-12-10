/**
 * The task's changed files: not committed yet and already on the branch.
 * A row is the name over its folder with +/−; tapping it opens the diff in
 * place, and the whole file is a tap further.
 */
import { changeTotals, diffBlocks, parsePatch, splitPath, type DeliveryChange, type WorkspacePatch } from "@dcc/mobile-core";
import { useBackend } from "@/backend/session";
import { errorMessage } from "@/backend/types";
import { alpha, font, makeStyles, radius, useTheme } from "@/theme";
import { haptic } from "@/ui/haptics";
import { HighlightedCode, languageOf } from "@/ui/RichText";
import Feather from "@expo/vector-icons/Feather";
import { router } from "expo-router";
import { useEffect, useMemo, useState } from "react";
import { ActivityIndicator, Pressable, ScrollView, StyleSheet, Text, View } from "react-native";

export function FileList({
	workspaceId,
	local,
	committed,
	baseBranch,
}: {
	workspaceId: string;
	local: DeliveryChange[];
	committed: DeliveryChange[];
	baseBranch: string;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const [chosen, setChosen] = useState<"local" | "branch" | null>(null);
	const [openPath, setOpenPath] = useState<string | null>(null);
	// Local first when there is anything to commit; the branch otherwise.
	const tab = chosen ?? (local.length > 0 || committed.length === 0 ? "local" : "branch");
	const shown = tab === "local" ? local : committed;
	const totals = changeTotals(shown);
	const both = local.length > 0 && committed.length > 0;
	if (local.length === 0 && committed.length === 0) return null;
	return (
		<View style={{ gap: 8 }}>
			<View style={styles.head}>
				{both ? (
					<View style={styles.tabs} accessibilityRole="tablist">
						{(
							[
								["local", `Não commitados · ${local.length}`],
								["branch", `Na branch · ${committed.length}`],
							] as const
						).map(([key, label]) => (
							<Pressable
								key={key}
								onPress={() => {
									haptic("select");
									setChosen(key);
									setOpenPath(null);
								}}
								accessibilityRole="tab"
								accessibilityState={{ selected: tab === key }}
								style={[styles.tab, tab === key && styles.tabOn]}
							>
								<Text style={[styles.tabText, tab === key && { color: color.fg }]}>{label}</Text>
							</Pressable>
						))}
					</View>
				) : (
					<Text style={styles.label}>{tab === "local" ? `NÃO COMMITADOS · ${local.length}` : `NA BRANCH · ${committed.length}`}</Text>
				)}
				<View style={{ flex: 1 }} />
				<Text style={styles.totals}>
					<Text style={{ color: color.accent }}>+{totals.additions}</Text> <Text style={{ color: color.danger }}>−{totals.deletions}</Text>
				</Text>
			</View>
			<View style={styles.list}>
				{shown.map((change, i) => (
					<FileRow
						key={change.path}
						change={change}
						first={i === 0}
						workspaceId={workspaceId}
						local={tab === "local"}
						open={openPath === change.path}
						onToggle={() => setOpenPath((current) => (current === change.path ? null : change.path))}
					/>
				))}
			</View>
			{shown.length === 0 ? <Text style={styles.empty}>Nada além de {baseBranch}.</Text> : null}
		</View>
	);
}

function FileRow({
	change,
	first,
	workspaceId,
	local,
	open,
	onToggle,
}: {
	change: DeliveryChange;
	first: boolean;
	workspaceId: string;
	/** Local changes have a patch against HEAD; committed ones open as the file. */
	local: boolean;
	open: boolean;
	onToggle: () => void;
}) {
	const { color } = useTheme();
	const styles = useStyles();
	const { name, dir } = splitPath(change.path);
	const added = change.status === "??" || change.status === "?" || change.status === "A";
	const deleted = change.status === "D";
	const blocks = diffBlocks(change.insertions, change.deletions);
	const dot = added ? color.accent : deleted ? color.danger : local ? color.waitFill : color.faint;
	return (
		<View style={!first && styles.separated}>
			<Pressable
				onPress={() => {
					haptic("select");
					onToggle();
				}}
				accessibilityRole="button"
				accessibilityState={{ expanded: open }}
				accessibilityLabel={`${change.path}, ${change.insertions} linhas a mais, ${change.deletions} a menos`}
				style={({ pressed }) => [styles.row, pressed && { backgroundColor: color.elevated }]}
			>
				<View style={[styles.dot, { backgroundColor: dot }]} />
				<View style={{ flex: 1, minWidth: 0, gap: 1 }}>
					<Text style={styles.name} numberOfLines={1}>
						{name}
					</Text>
					<Text style={styles.dir} numberOfLines={1}>
						{[dir.replace(/\/$/, ""), added ? "novo" : deleted ? "removido" : null].filter(Boolean).join(" · ") || "raiz"}
					</Text>
				</View>
				<View style={styles.stat}>
					<Text style={styles.statText}>
						<Text style={{ color: color.accent }}>+{change.insertions}</Text> <Text style={{ color: color.danger }}>−{change.deletions}</Text>
					</Text>
					<View style={styles.blocks}>
						{blocks.map((kind, i) => (
							<View
								key={i}
								style={[styles.block, { backgroundColor: kind === "add" ? color.accent : kind === "del" ? color.danger : color.border }]}
							/>
						))}
					</View>
				</View>
				<Feather name="chevron-right" size={15} color={color.faint} style={open ? { transform: [{ rotate: "90deg" }] } : undefined} />
			</Pressable>
			{open ? (
				<View style={styles.expanded}>
					{local ? <PatchView workspaceId={workspaceId} path={change.path} /> : <Text style={styles.muted}>Mudança já commitada na branch.</Text>}
					{!deleted ? (
						<Pressable
							onPress={() => router.push({ pathname: "/file", params: { workspace: workspaceId, path: change.path } })}
							accessibilityRole="button"
							style={({ pressed }) => [styles.openFile, pressed && { opacity: 0.7 }]}
						>
							<Feather name="maximize-2" size={13} color={color.fg} />
							<Text style={styles.openFileText}>Ver o arquivo inteiro</Text>
						</Pressable>
					) : null}
				</View>
			) : null}
		</View>
	);
}

/** Long patches stay readable on a phone; the full file is a tap away. */
const MAX_PATCH_LINES = 400;

/** The file's patch against HEAD, line by line with old/new numbers. */
function PatchView({ workspaceId, path }: { workspaceId: string; path: string }) {
	const backend = useBackend();
	const { color } = useTheme();
	const styles = useStyles();
	const [patch, setPatch] = useState<WorkspacePatch | null>(null);
	const [error, setError] = useState<string | null>(null);
	useEffect(() => {
		let cancelled = false;
		backend
			.request<WorkspacePatch>("GET", `/api/v1/mobile/workspaces/${encodeURIComponent(workspaceId)}/patch?path=${encodeURIComponent(path)}`)
			.then((next) => {
				if (!cancelled) setPatch(next);
			})
			.catch((err) => {
				if (!cancelled) setError(errorMessage(err, "Não deu para ler o diff."));
			});
		return () => {
			cancelled = true;
		};
	}, [backend, workspaceId, path]);
	const lines = useMemo(() => (patch ? parsePatch(patch.patch).slice(0, MAX_PATCH_LINES) : []), [patch]);
	if (error) return <Text style={[styles.muted, { color: color.danger }]}>{error}</Text>;
	if (!patch) return <ActivityIndicator color={color.mute} style={{ alignSelf: "flex-start" }} />;
	if (lines.length === 0) return <Text style={styles.muted}>Sem diferença em texto.</Text>;
	const lang = languageOf(path);
	return (
		<View style={styles.patch}>
			<ScrollView horizontal showsHorizontalScrollIndicator={false}>
				<View style={{ minWidth: "100%" }}>
					{lines.map((line, i) =>
						line.kind === "hunk" || line.kind === "note" ? (
							<Text key={i} style={styles.hunk}>
								{line.text}
							</Text>
						) : (
							<View
								key={i}
								style={[
									styles.patchLine,
									line.kind === "add" && { backgroundColor: alpha(color.accent, 0.12) },
									line.kind === "del" && { backgroundColor: alpha(color.danger, 0.12) },
								]}
							>
								<Text style={styles.lineNo}>{line.oldLine ?? ""}</Text>
								<Text style={styles.lineNo}>{line.newLine ?? ""}</Text>
								<Text style={[styles.sign, { color: line.kind === "add" ? color.accent : line.kind === "del" ? color.danger : color.faint }]}>
									{line.kind === "add" ? "+" : line.kind === "del" ? "−" : " "}
								</Text>
								<Text style={styles.patchCode}>
									<HighlightedCode code={line.text || " "} lang={lang} />
								</Text>
							</View>
						),
					)}
				</View>
			</ScrollView>
			{patch.truncated || lines.length === MAX_PATCH_LINES ? <Text style={[styles.muted, { padding: 10 }]}>O diff continua — veja o arquivo inteiro.</Text> : null}
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		head: { flexDirection: "row", alignItems: "center", gap: 8, paddingHorizontal: 4 },
		label: { fontFamily: font.mono, fontSize: 11, letterSpacing: 1.4, fontWeight: "600", color: color.mute },
		totals: { fontFamily: font.mono, fontSize: 12 },
		tabs: { flexDirection: "row", gap: 2, padding: 3, borderRadius: 11, backgroundColor: color.chip },
		tab: { height: 28, paddingHorizontal: 10, borderRadius: 8, alignItems: "center", justifyContent: "center" },
		tabOn: { backgroundColor: color.panel },
		tabText: { color: color.mute, fontSize: 12, fontWeight: "600" },
		list: { borderRadius: 18, overflow: "hidden", backgroundColor: color.panel, borderWidth: StyleSheet.hairlineWidth, borderColor: color.border },
		separated: { borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: color.border },
		row: { flexDirection: "row", alignItems: "center", gap: 12, paddingHorizontal: 14, paddingVertical: 9, minHeight: 54 },
		dot: { width: 8, height: 8, borderRadius: 4 },
		name: { color: color.fg, fontSize: 15, fontWeight: "500" },
		dir: { fontFamily: font.mono, color: color.mute, fontSize: 11 },
		stat: { alignItems: "flex-end", gap: 5 },
		statText: { fontFamily: font.mono, fontSize: 12, color: color.mute },
		blocks: { flexDirection: "row", gap: 2 },
		block: { width: 6, height: 6, borderRadius: 2 },
		empty: { color: color.mute, fontSize: 13, textAlign: "center", paddingVertical: 12 },
		muted: { color: color.mute, fontSize: 12, lineHeight: 17 },
		expanded: { paddingHorizontal: 12, paddingBottom: 12, gap: 10 },
		patch: { borderRadius: radius.md, overflow: "hidden", backgroundColor: color.bg, borderWidth: StyleSheet.hairlineWidth, borderColor: color.border },
		hunk: { fontFamily: font.mono, fontSize: 11, color: color.info, backgroundColor: alpha(color.info, 0.08), paddingHorizontal: 10, paddingVertical: 4 },
		patchLine: { flexDirection: "row", minHeight: 20, paddingRight: 12 },
		lineNo: { width: 30, fontFamily: font.mono, fontSize: 10, lineHeight: 20, color: color.faint, textAlign: "right" },
		sign: { width: 18, fontFamily: font.mono, fontSize: 12, lineHeight: 20, textAlign: "center" },
		patchCode: { fontFamily: font.mono, fontSize: 12, lineHeight: 20, color: color.fg },
		openFile: { flexDirection: "row", alignItems: "center", gap: 6, alignSelf: "flex-start", height: 34, paddingHorizontal: 12, borderRadius: 999, backgroundColor: color.chip },
		openFileText: { color: color.fg, fontSize: 13, fontWeight: "500" },
	}),
);
