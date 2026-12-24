/**
 * The home's "Equipe" (the approved mockup, `docs/mockups/agentes-celular.html`):
 * the Coordinator on top with its last answer, then "Precisa de você" in
 * amber and the rest of the team, each with its "now" line — green while it
 * works, amber while it waits on you, gray while still. A row opens the one
 * conversation, the Coordinator's plainly and a teammate's with it called.
 * A team with only what comes ready shows what it could be; reading shows
 * after 180 ms; a desktop that doesn't answer says so, and keeps what was read.
 */
import { arrangeTeam, coordinatorState, isCoordinator, teamIsOnlyTheHouse, teamLine, type ResidentAgent } from "@dcc/mobile-core";
import { useTeam } from "@/backend/residentAgents";
import { useComputers } from "@/backend/session";
import { makeStyles, radius } from "@/theme";
import { haptic } from "@/ui/haptics";
import { AwayTag } from "@/ui/MachineAway";
import { Button, SectionLabel } from "@/ui/primitives";
import { ResidentMascot } from "@/ui/ResidentMascot";
import { GroupedList, Row } from "@/ui/surfaces";
import { router } from "expo-router";
import { useEffect, useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";

/** The mockup's: a skeleton only once reading takes this long. */
const SKELETON_AFTER_MS = 180;
const COORDINATOR_FACE = { shape: "octopus", color: "ink" };

/** The one conversation; `to` calls a teammate in it ("@QA "). */
export function openConversation(to?: string) {
	haptic("tap");
	router.push(to ? { pathname: "/room", params: { to } } : "/room");
}

function clock(at: string | null): string {
	if (!at) return "";
	const date = new Date(at);
	if (Number.isNaN(date.getTime())) return "";
	return date.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
}

export function TeamPage({ now = Date.now() }: { now?: number }) {
	const { agents, status, refresh } = useTeam();
	const styles = useStyles();
	const computers = useComputers();
	const [slow, setSlow] = useState(false);
	useEffect(() => {
		if (status !== "loading") return;
		const timer = setTimeout(() => setSlow(true), SKELETON_AFTER_MS);
		return () => clearTimeout(timer);
	}, [status]);
	if (computers?.homeAway) return <AwayTeam agents={agents} name={computers.home.name} />;
	if (status === "loading" && agents.length === 0) return slow ? <Skeleton /> : null;
	const rows = arrangeTeam(agents);
	const coordinator = rows.find((row) => row.place === "coordinator")?.agent ?? null;
	const needsYou = rows.filter((row) => row.place === "needsYou");
	const team = rows.filter((row) => row.place === "team");
	return (
		<View style={styles.page}>
			{status === "offline" ? <Offline face={coordinator?.avatar ?? COORDINATOR_FACE} onRetry={refresh} /> : null}
			{coordinator ? <Hero agent={coordinator} now={now} /> : null}
			{needsYou.length > 0 ? (
				<View>
					<SectionLabel tone="wait" count={needsYou.length}>
						Precisa de você
					</SectionLabel>
					{needsYou.map(({ agent }) => (
						<MateRow key={agent.id} agent={agent} now={now} />
					))}
				</View>
			) : null}
			{team.length > 0 ? (
				<View>
					{needsYou.length > 0 ? <SectionLabel>Equipe</SectionLabel> : null}
					{team.map(({ agent }) => (
						<MateRow key={agent.id} agent={agent} now={now} />
					))}
				</View>
			) : null}
			{agents.length > 0 && teamIsOnlyTheHouse(agents) ? <EmptyTeam /> : null}
		</View>
	);
}

/** The team lives on the desktop: who is in it, faded, until that is back. */
function AwayTeam({ agents, name }: { agents: ResidentAgent[]; name: string }) {
	const styles = useStyles();
	return (
		<View>
			{agents.length > 0 ? (
				<GroupedList inset={58}>
					{arrangeTeam(agents).map(({ agent }) => (
						<Row
							key={agent.id}
							dimmed
							leading={<ResidentMascot avatar={agent.avatar} state="asleep" badge={null} size={32} />}
							title={agent.name}
							detail={`no ${name}`}
							trailing={<AwayTag />}
							accessibilityLabel={`${agent.name}, fora do ar`}
						/>
					))}
				</GroupedList>
			) : null}
			<Text style={styles.awayNote}>A equipe mora no {name} e volta com ele.</Text>
		</View>
	);
}

/** The Coordinator, with what it said last. */
function Hero({ agent, now }: { agent: ResidentAgent; now: number }) {
	const styles = useStyles();
	const line = teamLine(agent, now);
	const busy = line.tone !== "quiet";
	const text = busy ? line.text : (agent.said?.text ?? "Pronto para o primeiro pedido");
	const time = busy ? "" : clock(agent.said?.at ?? null);
	return (
		<Pressable
			onPress={() => openConversation()}
			accessibilityRole="button"
			accessibilityLabel={`${agent.name}. ${text}`}
			accessibilityHint="Abre a conversa com a equipe"
			style={({ pressed }) => [styles.hero, pressed && styles.pressed]}
		>
			<ResidentMascot avatar={agent.avatar} state={coordinatorState(agent.state)} size={48} />
			<View style={styles.grow}>
				<Text style={styles.heroName} numberOfLines={1}>
					{agent.name}
				</Text>
				<Text style={[styles.heroLine, line.tone === "urgent" && styles.urgent, line.tone === "active" && styles.active]} numberOfLines={1}>
					{text}
				</Text>
			</View>
			{time ? <Text style={styles.time}>{time}</Text> : null}
		</Pressable>
	);
}

function MateRow({ agent, now }: { agent: ResidentAgent; now: number }) {
	const styles = useStyles();
	const line = teamLine(agent, now);
	return (
		<Pressable
			onPress={() => openConversation(isCoordinator(agent) ? undefined : agent.name)}
			accessibilityRole="button"
			accessibilityLabel={`${agent.name}. ${line.text}`}
			accessibilityHint="Abre a conversa com este agente chamado"
			style={({ pressed }) => [styles.mate, pressed && styles.pressed]}
		>
			<ResidentMascot avatar={agent.avatar} state={agent.state} size={32} />
			<View style={styles.grow}>
				<Text style={styles.name} numberOfLines={1}>
					{agent.name}
				</Text>
				<Text style={[styles.line, line.tone === "urgent" && styles.urgent, line.tone === "active" && styles.active]} numberOfLines={1}>
					{line.text}
				</Text>
			</View>
			{line.time ? <Text style={[styles.time, line.tone === "urgent" && styles.urgent]}>{line.time}</Text> : null}
		</Pressable>
	);
}

/** Only the Coordinator and the Reviewer: the team it could be, asleep. */
function EmptyTeam() {
	const styles = useStyles();
	return (
		<View style={styles.empty} accessibilityRole="summary">
			<View style={styles.sleepers}>
				<ResidentMascot avatar={{ shape: "drop", color: "blue" }} state="asleep" badge={null} size={32} />
				<ResidentMascot avatar={{ shape: "block", color: "green" }} state="asleep" badge={null} size={32} />
				<ResidentMascot avatar={{ shape: "ghost", color: "violet" }} state="asleep" badge={null} size={32} />
			</View>
			<Text style={styles.emptyTitle}>Dê um trabalho a alguém</Text>
			<Text style={styles.emptyBody}>Crie colegas no computador, em Agentes › Novo agente.</Text>
		</View>
	);
}

function Skeleton() {
	const styles = useStyles();
	return (
		<View style={styles.page} accessibilityRole="progressbar" accessibilityLabel="Lendo a equipe">
			{[0, 1].map((index) => (
				<View key={index} style={styles.mate}>
					<View style={styles.skelFace} />
					<View style={[styles.grow, { gap: 7 }]}>
						<View style={[styles.skel, { width: "40%" }]} />
						<View style={[styles.skel, { width: "75%" }]} />
					</View>
				</View>
			))}
		</View>
	);
}

function Offline({ face, onRetry }: { face: { shape: string; color: string }; onRetry: () => void }) {
	const styles = useStyles();
	return (
		<View style={styles.offline}>
			<View style={styles.offlineHead}>
				<ResidentMascot avatar={face} state="asleep" pose="failed" badge="failed" size={24} />
				<Text style={styles.offlineTitle}>A equipe não respondeu</Text>
			</View>
			<Text style={styles.offlineBody}>O computador está desligado ou sem rede. Tente de novo quando ele voltar.</Text>
			<Button label="Tentar de novo" variant="ghost" onPress={onRetry} style={styles.retry} />
		</View>
	);
}

const useStyles = makeStyles((color) =>
	StyleSheet.create({
		page: { gap: 18 },
		grow: { flex: 1, minWidth: 0 },
		pressed: { opacity: 0.7 },
		awayNote: { color: color.mute, fontSize: 12, lineHeight: 17, marginTop: 8, paddingHorizontal: 4 },
		hero: {
			flexDirection: "row",
			alignItems: "center",
			gap: 12,
			padding: 12,
			borderRadius: radius.lg,
			borderWidth: 1,
			borderColor: color.border,
			backgroundColor: color.panel,
		},
		heroName: { color: color.fg, fontSize: 16, fontWeight: "600" },
		heroLine: { color: color.mute, fontSize: 13.5, marginTop: 1 },
		time: { color: color.mute, fontSize: 12.5, alignSelf: "flex-start" },
		mate: { flexDirection: "row", alignItems: "center", gap: 12, paddingVertical: 9, paddingHorizontal: 4 },
		name: { color: color.fg, fontSize: 15.5, fontWeight: "600" },
		line: { color: color.mute, fontSize: 13.5, marginTop: 1 },
		urgent: { color: color.wait },
		active: { color: color.accent },
		empty: {
			alignItems: "center",
			padding: 16,
			borderRadius: 14,
			borderWidth: 1,
			borderStyle: "dashed",
			borderColor: color.border,
		},
		sleepers: { flexDirection: "row", gap: 4, marginBottom: 8 },
		emptyTitle: { color: color.fg, fontSize: 14.5, fontWeight: "600" },
		emptyBody: { color: color.mute, fontSize: 13, marginTop: 2, textAlign: "center" },
		skelFace: { width: 32, height: 32, borderRadius: 16, backgroundColor: color.chip },
		skel: { height: 11, borderRadius: 6, backgroundColor: color.chip },
		offline: { padding: 12, borderRadius: radius.lg, borderWidth: 1, borderColor: color.border, backgroundColor: color.panel },
		offlineBody: { color: color.mute, fontSize: 13, marginTop: 4 },
		offlineHead: { flexDirection: "row", alignItems: "center", gap: 8 },
		offlineTitle: { color: color.fg, fontSize: 14, fontWeight: "700" },
		retry: { alignSelf: "flex-start", marginTop: 8 },
	}),
);
