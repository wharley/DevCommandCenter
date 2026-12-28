/** Tasks sent from the home that its lists do not have yet: being created, or refused. */
import { taskTitle } from "@dcc/mobile-core";
import { StyleSheet, Text, View } from "react-native";
import { makeStyles, useTheme } from "../../theme";
import { Button, Mono, Panel } from "../../ui/primitives";
import { AgentMascot } from "../../ui/sprites";
import { Row } from "../../ui/surfaces";
import { openThread } from "../rows";
import type { Creation } from "./NewTaskProvider";

/** Under "Rodando", until the list brings the task itself. */
export function CreatingRow({ creation }: { creation: Creation }) {
	const { color } = useTheme();
	const { body } = creation.request;
	const { sessionId } = creation;
	return (
		<Row
			onPress={sessionId ? () => openThread(sessionId) : undefined}
			accessibilityLabel={`${body.title}, criando em ${creation.place}`}
			leading={<AgentMascot provider={body.providerId} model={body.model} state="working" size={30} />}
			title={body.title}
			detail={
				<Mono style={{ fontSize: 12, color: color.accent }} numberOfLines={1}>
					{sessionId ? "rodando" : "criando"} · {creation.place}
				</Mono>
			}
		/>
	);
}

/** The computer did not make it: why, and the request kept to send again. */
export function FailedCreation({ creation, onRetry, onDiscard }: { creation: Creation; onRetry: () => void; onDiscard: () => void }) {
	const styles = useStyles();
	const { sessionId } = creation;
	return (
		<Panel tone="danger" style={styles.panel}>
			<Text style={styles.title} numberOfLines={2}>
				{creation.request.body.title || taskTitle(creation.request.body.prompt)}
			</Text>
			<Text style={styles.error}>{creation.error}</Text>
			<View style={styles.actions}>
				<Button label="Descartar" variant="ghost" style={{ flex: 1 }} onPress={onDiscard} />
				{sessionId ? (
					<Button
						label="Abrir a conversa"
						style={{ flex: 1 }}
						onPress={() => {
							onDiscard();
							openThread(sessionId);
						}}
					/>
				) : (
					<Button label="Tentar de novo" style={{ flex: 1 }} onPress={onRetry} />
				)}
			</View>
		</Panel>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		panel: { gap: 8 },
		title: { color: color.fg, fontSize: 15, fontWeight: "500" },
		error: { color: color.danger, fontSize: 13, lineHeight: 18 },
		actions: { flexDirection: "row", gap: 8, marginTop: 4 },
	}),
);
