/** The sheets behind the composer's chips: project, computer, where it runs, agent and model. */
import { noProjectLabel, repositoryLabel, type CatalogMachine } from "@dcc/mobile-core";
import Feather from "@expo/vector-icons/Feather";
import { StyleSheet, Text } from "react-native";
import { makeStyles, useTheme } from "../../theme";
import { ConversationGlyph } from "../../ui/ConversationGlyph";
import { haptic } from "../../ui/haptics";
import { isAway } from "../../ui/MachineAway";
import { ModelSheet } from "../../ui/ModelSheet";
import { PickerSheet } from "../../ui/PickerSheet";
import { ProjectGlyph } from "../../ui/sprites";
import { GroupedList, Row } from "../../ui/surfaces";
import type { NewTaskDraft } from "./useNewTaskDraft";

export type ContextPicker = "project" | "computer" | "where" | "agent";

export function ContextSheets({ draft, picker, onClose }: { draft: NewTaskDraft; picker: ContextPicker | null; onClose: () => void }) {
	const { color } = useTheme();
	const styles = useStyles();
	const { place, machines, machineId, desktopName, desktopAway, repository, worktree, provider, model } = draft;
	const check = <Feather name="check" size={18} color={color.accent} />;
	const pick = (apply: () => void) => () => {
		haptic("select");
		apply();
		onClose();
	};
	return (
		<>
			<PickerSheet visible={picker === "project"} title="Projeto" onClose={onClose}>
				<GroupedList>
					<Row
						onPress={draft.conversationRefused ? undefined : pick(draft.startConversation)}
						dimmed={!!draft.conversationRefused}
						leading={<ConversationGlyph size={30} />}
						title={noProjectLabel()}
						detail={<Text style={styles.detail}>{draft.conversationRefused ?? "Só conversar, sem repositório"}</Text>}
						trailing={draft.conversation ? check : null}
					/>
				</GroupedList>
				{place?.repositories.length ? <GroupedList inset={54}>
					{place.repositories.map((repo) => (
						<Row
							key={repo.id}
							onPress={pick(() => draft.setRepositoryId(repo.id))}
							leading={
								<ProjectGlyph icon={repo.icon === "logo" ? repo.logo : repo.icon} color={repo.color} seed={repo.rootPath} size={30} />
							}
							title={repositoryLabel(repo)}
							trailing={repo.id === repository?.id ? check : null}
						/>
					))}
				</GroupedList> : null}
			</PickerSheet>

			<PickerSheet visible={picker === "computer"} title="Computador" onClose={onClose}>
				<GroupedList inset={54}>
					<Row
						onPress={desktopAway ? undefined : pick(() => draft.chooseComputer(null))}
						dimmed={desktopAway}
						leading={<Feather name="monitor" size={18} color={color.mute} />}
						title={desktopName}
						detail={desktopAway ? "fora do ar" : undefined}
						trailing={machineId === null ? check : null}
					/>
					{machines.map((option) => (
						<Row
							key={option.id}
							// Away: listed, but no task can be made there (Orca: "Offline").
							onPress={isAway(option.reach) ? undefined : pick(() => draft.chooseComputer(option.id))}
							dimmed={isAway(option.reach)}
							leading={<Feather name="server" size={18} color={color.mute} />}
							title={option.name}
							detail={reachText(option)}
							trailing={option.id === machineId ? check : null}
						/>
					))}
				</GroupedList>
			</PickerSheet>

			<PickerSheet visible={picker === "where"} title="Onde roda" onClose={onClose}>
				<GroupedList inset={54}>
					<Row
						onPress={pick(() => draft.setWorktree(true))}
						leading={<Feather name="git-branch" size={18} color={color.mute} />}
						title="Novo worktree"
						detail={repository?.baseBranch ? `Uma cópia isolada a partir de ${repository.baseBranch}` : "Uma cópia isolada do projeto"}
						trailing={worktree ? check : null}
					/>
					<Row
						onPress={pick(() => draft.setWorktree(false))}
						leading={<Feather name="folder" size={18} color={color.mute} />}
						title="Checkout atual"
						detail="Edita direto a pasta do projeto no computador"
						trailing={worktree ? null : check}
					/>
				</GroupedList>
			</PickerSheet>

			<ModelSheet
				visible={picker === "agent"}
				providers={place?.providers ?? []}
				value={provider ? { providerId: provider.id, model, effort: null, fast: false } : null}
				// The desktop does not take an effort when it creates a task yet.
				showEffort={false}
				onChange={(next) => draft.setAgent(next.providerId, next.model)}
				onClose={onClose}
			/>
		</>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		detail: { color: color.mute, fontSize: 13, lineHeight: 18 },
	}),
);

/** What the computer knows of a paired machine now. */
function reachText(machine: CatalogMachine): string {
	switch (machine.reach) {
		case "online":
			return "conectada";
		case "connecting":
			return "conectando";
		case "away":
			return "fora do ar";
	}
}
