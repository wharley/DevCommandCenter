/**
 * Where the task goes, always in sight over what is being written: the
 * project, the computer (with a paired machine) and the worktree, each
 * opening its sheet. A conversation without a project has no worktree. The project keeps its whole name — the row wraps before
 * it cuts one.
 */
import { noProjectLabel, repositoryLabel } from "@dcc/mobile-core";
import Feather from "@expo/vector-icons/Feather";
import type { ReactNode } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import { makeStyles, useTheme } from "../../theme";
import { haptic } from "../../ui/haptics";
import { ProjectGlyph } from "../../ui/sprites";
import type { ContextPicker } from "./ContextSheets";
import type { NewTaskDraft } from "./useNewTaskDraft";

export function ContextChips({ draft, onOpen }: { draft: NewTaskDraft; onOpen: (picker: ContextPicker) => void }) {
	const { color } = useTheme();
	const styles = useStyles();
	const { repository, place, machines, machineId, computerName, placeAway, worktree, conversation } = draft;
	const label = conversation ? noProjectLabel() : repository ? repositoryLabel(repository) : null;
	const choices = (place?.repositories.length ?? 0) > 0 || draft.conversationRefused === null;
	return (
		<View style={styles.row}>
			<ContextChip
				label={label ?? (place?.repositories.length ? "Escolha o projeto" : "Nenhum projeto")}
				accessibilityLabel={`Projeto: ${label ?? "nenhum"}. Trocar`}
				onPress={place && choices ? () => onOpen("project") : undefined}
			>
				{repository ? (
					<ProjectGlyph
						icon={repository.icon === "logo" ? repository.logo : repository.icon}
						color={repository.color}
						seed={repository.rootPath}
						size={20}
					/>
				) : (
					<Feather name={conversation ? "message-circle" : "folder"} size={14} color={color.mute} />
				)}
			</ContextChip>
			{machines.length > 0 || placeAway ? (
				<ContextChip
					label={computerName}
					accessibilityLabel={`Computador: ${computerName}${placeAway ? ", fora do ar" : ""}. Trocar`}
					onPress={() => onOpen("computer")}
				>
					<Feather name={machineId ? "server" : "monitor"} size={14} color={placeAway ? color.wait : color.mute} />
				</ContextChip>
			) : null}
			{conversation ? null : <ContextChip
				end
				accessibilityLabel={`Onde roda: ${worktree ? "novo worktree" : "checkout atual"}. Trocar`}
				onPress={() => onOpen("where")}
			>
				<Feather name={worktree ? "git-branch" : "folder"} size={15} color={worktree ? color.accent : color.wait} />
			</ContextChip>}
		</View>
	);
}

function ContextChip({
	children,
	label,
	accessibilityLabel,
	onPress,
	end = false,
}: {
	children: ReactNode;
	label?: string;
	accessibilityLabel: string;
	onPress?: () => void;
	/** Pushed to the end of its line. */
	end?: boolean;
}) {
	const styles = useStyles();
	return (
		<Pressable
			onPress={() => {
				haptic("select");
				onPress?.();
			}}
			disabled={!onPress}
			hitSlop={{ top: 6, bottom: 4 }}
			accessibilityRole="button"
			accessibilityLabel={accessibilityLabel}
			style={({ pressed }) => [styles.chip, end && styles.end, pressed && { opacity: 0.7 }]}
		>
			{children}
			{label ? (
				<Text style={styles.label} numberOfLines={1}>
					{label}
				</Text>
			) : null}
		</Pressable>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		row: { flexDirection: "row", flexWrap: "wrap", gap: 6 },
		chip: {
			flexDirection: "row",
			alignItems: "center",
			gap: 6,
			height: 36,
			minWidth: 36,
			maxWidth: "100%",
			justifyContent: "center",
			paddingHorizontal: 8,
			borderRadius: 12,
			backgroundColor: color.chip,
		},
		end: { marginLeft: "auto" },
		label: { color: color.fg, fontSize: 13, fontWeight: "500", flexShrink: 1 },
	}),
);
