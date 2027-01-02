#!/usr/bin/env node

import { randomUUID } from "node:crypto";
import { spawnSync } from "node:child_process";
import readline from "node:readline";

import { getSessionInfo, query } from "@anthropic-ai/claude-agent-sdk";
import {
	dccMcpQueryOptions,
	failedDccMcpStatus,
	normalizeDccMcpServers,
} from "./mcp-config.mjs";
import { waitForDccMcpReadiness } from "./mcp-readiness.mjs";
import {
	closeWarmEntry,
	createInputChannel,
	createQueryReader,
	createWarmSlot,
	discardBuffered,
	readTurn,
	warmKey,
} from "./warm-query.mjs";
import { promptImageBlocks } from "./prompt-images.mjs";
import { handlePermissionRequest } from "./permission-bridge.mjs";
import {
	mergedDisallowedTools,
	readOnlyDenial,
	resolveClaudeApprovalOptions,
} from "./approval-policy.mjs";
import { createDccMcpPermissionHooks } from "./mcp-permission-hook.mjs";
import { createNativeSubagentHooks } from "./native-subagent-hook.mjs";
import { finishTurn } from "./turn-lifecycle.mjs";
import { createTurnInput, SESSION_STATE_ENV } from "./turn-input.mjs";
import { alwaysOnEnv } from "./always-on-ports.mjs";
import { DCC_AGENT_SESSION_ENV, DCC_SESSION_SETTINGS } from "./dcc-plugin.mjs";
import { waitForPendingResponse } from "./pending-response.mjs";
import { claudeCommand, resolveClaudeExecutable } from "./claude-executable.mjs";
import { runDevice } from "./device.mjs";
import {
	adoptNativeSession,
	createTurnTrace,
	initialNativeResumeAt,
	initialNativeResumeId,
	nativeResumeQueryOptions,
	recordTurnStderr,
	runTurnWithNativeResume,
} from "./native-resume.mjs";

const SIDECAR_VERSION = "0.3.32";

function emit(value) {
	process.stdout.write(`${JSON.stringify(value)}\n`);
}

let claudeBinPath;

function runClaudeCommand(args) {
	const invocation = claudeCommand(claudeBinPath, args);
	const result = spawnSync(invocation.command, invocation.args, {
		stdio: ["ignore", "pipe", "pipe"],
		env: process.env,
		encoding: "utf8",
		timeout: 10_000,
	});
	if (result.error) {
		throw new Error(`Could not run Claude Code at ${claudeBinPath} (${result.error.code}). Check your Claude Code installation${invocation.command === "node" ? " and Node.js" : ""}, then check the provider again.`);
	}
	if (result.signal) {
		throw new Error(`Claude Code at ${claudeBinPath} was terminated by ${result.signal} during ${args.join(" ")}. Check the provider again.`);
	}
	return result;
}

function readClaudeVersion() {
	const result = runClaudeCommand(["--version"]);
	const version = result.stdout.trim();
	const match = /^(\d+)\.(\d+)\.(\d+)(?:\s+\(Claude Code\))?$/.exec(version);
	if (result.status !== 0 || !match) {
		throw new Error(`Could not identify the installed Claude Code version at ${claudeBinPath} (exit ${result.status}). Update or repair Claude Code, then check the provider again.`);
	}
	return { version, parts: match.slice(1).map(Number) };
}

function handleAuthStatus() {
	// Older CLIs can interpret unknown subcommands as prompts. Check the command
	// introduction version instead of parsing human-readable --help output.
	// https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md#2141
	// This is the auth-command minimum, not an SDK compatibility guarantee.
	const { version, parts: [major, minor, patch] } = readClaudeVersion();
	if (major < 2 || (major === 2 && (minor < 1 || (minor === 1 && patch < 41)))) {
		throw new Error(`Claude Code ${version} at ${claudeBinPath} does not support authentication checks (requires 2.1.41 or newer). Update Claude Code at this path, then run \`claude auth login\` and check the provider again.`);
	}
	const result = runClaudeCommand(["auth", "status"]);

	if (result.stdout) {
		process.stdout.write(result.stdout);
	}
	if (result.stderr) {
		process.stderr.write(result.stderr);
	}
	process.exit(result.status ?? 1);
}

function updateResumeSessionId(message, state, trace) {
	if (
		message &&
		message.type === "system" &&
		message.subtype === "init" &&
		typeof message.session_id === "string" &&
		message.session_id.length > 0
	) {
		adoptNativeSession(state, message.session_id);
		trace.sawInit = true;
	}
}

function normalizeEffort(effort) {
	if (typeof effort !== "string") {
		return undefined;
	}

	switch (effort.trim().toLowerCase()) {
		case "low":
		case "medium":
		case "high":
		case "xhigh":
		case "max":
			return effort.trim().toLowerCase();
		default:
			return undefined;
	}
}

function buildSystemPrompt(fastMode, toolInstructions) {
	const appendParts = [
		fastMode === true
			? "Keep the final assistant reply concise. Lead with the outcome; use short descriptive Markdown headings only when the reply spans distinct topics."
			: "Explain enough for the user to follow the result. In longer final replies, lead with the outcome and separate distinct topics with short descriptive Markdown headings and readable paragraphs.",
	];
	if (typeof toolInstructions === "string" && toolInstructions.trim().length > 0) {
		appendParts.push(toolInstructions.trim());
	}

	if (appendParts.length === 0) {
		return undefined;
	}

	return {
		type: "preset",
		preset: "claude_code",
		append: appendParts.join("\n\n"),
	};
}

function normalizeQuestions(input) {
	const rawQuestions = Array.isArray(input?.questions)
		? input.questions
		: typeof input?.question === "string"
			? [
					{
						header: "Question",
						question: input.question,
						options: Array.isArray(input?.options) ? input.options : [],
					},
				]
			: [];

	return rawQuestions.map((question, index) => ({
		id:
			typeof question?.question === "string" && question.question.trim().length > 0
				? question.question.trim()
				: `q-${index + 1}`,
		header:
			typeof question?.header === "string" && question.header.trim().length > 0
				? question.header.trim()
				: `Question ${index + 1}`,
		question:
			typeof question?.question === "string" ? question.question.trim() : "",
		options: Array.isArray(question?.options)
			? question.options
					.map((option) => ({
						label: typeof option?.label === "string" ? option.label.trim() : "",
						description:
							typeof option?.description === "string"
								? option.description.trim()
								: "",
					}))
					.filter((option) => option.label.length > 0)
			: [],
	}));
}

function normalizeAnswerEntries(rawAnswers) {
	if (Array.isArray(rawAnswers)) {
		return rawAnswers
			.map((entry) => ({
				question:
					typeof entry?.question === "string" ? entry.question.trim() : "",
				answer: typeof entry?.answer === "string" ? entry.answer.trim() : "",
			}))
			.filter((entry) => entry.question.length > 0);
	}

	if (!rawAnswers || typeof rawAnswers !== "object") {
		return [];
	}

	return Object.entries(rawAnswers)
		.map(([question, answer]) => ({
			question: question.trim(),
			answer: typeof answer === "string" ? answer.trim() : "",
		}))
		.filter((entry) => entry.question.length > 0);
}

function answersToMap(answers) {
	return Object.fromEntries(
		answers
			.filter((entry) => entry.question.length > 0)
			.map((entry) => [entry.question, entry.answer]),
	);
}

function extractPlanMarkdown(input) {
	if (!input || typeof input !== "object") {
		return null;
	}

	return typeof input.plan === "string" && input.plan.trim().length > 0
		? input.plan.trim()
		: null;
}

async function handleAskUserQuestion(input, options, state) {
	const requestId =
		typeof options?.toolUseID === "string" && options.toolUseID.trim().length > 0
			? options.toolUseID.trim()
			: randomUUID();
	const questions = normalizeQuestions(input);

	emit({
		type: "dcc_user_input_request",
		request_id: requestId,
		questions,
	});

	const { value: answers, aborted } = await waitForPendingResponse(
		state.pendingUserInputs, requestId, options.signal, [],
	);

	const normalizedAnswers = normalizeAnswerEntries(answers);
	emit({
		type: "dcc_user_input_resolved",
		request_id: requestId,
		answers: normalizedAnswers,
	});

	if (aborted) {
		return {
			behavior: "deny",
			message: "User input request was cancelled.",
		};
	}

	return {
		behavior: "allow",
		updatedInput: {
			...(input && typeof input === "object" ? input : {}),
			questions: Array.isArray(input?.questions)
				? input.questions
				: questions.map((question) => ({
						header: question.header,
						question: question.question,
						options: question.options,
					})),
			answers: answersToMap(normalizedAnswers),
		},
	};
}

async function runTurn(payload, state, trace = createTurnTrace()) {
	const prompt = typeof payload?.prompt === "string" ? payload.prompt : "";
	let additionalDirectories = [];
	try {
		const configuredDirectories = JSON.parse(
			process.env.DCC_ADDITIONAL_DIRECTORIES || "[]",
		);
		if (Array.isArray(configuredDirectories)) {
			additionalDirectories = configuredDirectories.filter(
				(value) => typeof value === "string" && value.trim().length > 0,
			);
		}
	} catch {
		// Rust validates and serializes this value. Ignore malformed manual overrides.
	}
	const mcpOptions = dccMcpQueryOptions(state.mcpProjection);
	const hasDccMcpServers =
		Object.keys(state.mcpProjection.servers).length > 0;
	const approvalOptions = resolveClaudeApprovalOptions(
		payload,
		additionalDirectories,
	);
	const imageBlocks = await promptImageBlocks(prompt);
	// A conversation DCC keeps warm reuses the query its last turn left open,
	// when this turn asks for the same options (`warm-query.mjs`).
	const keepWarm = payload?.keepWarm === true;
	const key = keepWarm
		? warmKey(payload, state.mcpProjection, process.env, approvalOptions.sandbox)
		: null;
	if (!keepWarm) {
		state.warm.drop();
	}
	let kept = keepWarm ? state.warm.take(key) : null;
	if (kept && (await discardBuffered(kept.reader)).ended) {
		closeWarmEntry(kept);
		kept = null;
	}
	if (kept) {
		return runKeptTurn(kept, { prompt, imageBlocks }, state, trace);
	}
	// The prompt stays open during the turn so steering can add guidance. With
	// DCC MCP servers the first message waits until they are attached.
	const channel = keepWarm ? createInputChannel() : null;
	const turnInput = createTurnInput({ channel });
	if (!hasDccMcpServers) {
		turnInput.start(prompt, imageBlocks);
	}
	state.activeTurnInput = turnInput;
	const q = query({
		prompt: turnInput.stream,
		options: {
			cwd: process.cwd(),
			env: { ...process.env, ...SESSION_STATE_ENV, ...DCC_AGENT_SESSION_ENV, ...alwaysOnEnv() },
			additionalDirectories,
			pathToClaudeCodeExecutable: claudeBinPath,
			executable: "node",
			model: process.env.DCC_MODEL || undefined,
			...nativeResumeQueryOptions(state),
			...approvalOptions,
			includePartialMessages: true,
			settingSources: ["user", "project", "local"],
			settings: DCC_SESSION_SETTINGS,
			// The SDK's newer 'initialize' delivery needs Claude Code 2.1.327, and
			// the CLI here is the person's own, which can be older than that.
			settingsDelivery: "argv",
			mcpServersDelivery: "argv",
			...mcpOptions,
			...mergedDisallowedTools(approvalOptions, mcpOptions),
			hooks: {
				...createNativeSubagentHooks(emit),
				...(hasDccMcpServers
					? createDccMcpPermissionHooks(state, emit)
					: {}),
			},
			// Only a bounded tail is kept, to recognize a refused resume.
			stderr: (data) => recordTurnStderr(trace, data),
			effort: normalizeEffort(payload?.effort),
			systemPrompt: buildSystemPrompt(payload?.fastMode, payload?.toolInstructions),
			canUseTool: async (toolName, input, options) => {
				if (toolName === "AskUserQuestion") {
					return handleAskUserQuestion(input, options, state);
				}
				if (toolName === "ExitPlanMode") {
					const plan = extractPlanMarkdown(input);
					if (plan) {
						emit({
							type: "dcc_plan_captured",
							tool_use_id: options?.toolUseID ?? null,
							plan,
						});
					}
					return {
						behavior: "deny",
						message:
							"The client captured your proposed plan. Stop here and wait for the user's next turn.",
					};
				}
				return (
					readOnlyDenial(payload) ??
					handlePermissionRequest(toolName, input, options, state, emit)
				);
			},
		},
	});
	let terminalResult = null;
	// Set when the turn ended cleanly on a query worth keeping.
	let warm = null;

	try {
		let mcpStatus;
		try {
			mcpStatus = await waitForDccMcpReadiness(
				q,
				state.mcpProjection,
				{
					onSnapshot(snapshot) {
						emit({
							type: "dcc_mcp_status",
							failed: snapshot.failed,
							servers: snapshot.servers,
						});
					},
				},
			);
		} catch {
			mcpStatus = failedDccMcpStatus(state.mcpProjection);
			emit({
				type: "dcc_mcp_status",
				failed: mcpStatus.failed,
				servers: mcpStatus.servers,
			});
		}
		// A server that failed to attach is reported in the status above and
		// simply left out: one broken integration never stops the turn.
		turnInput.start(prompt, imageBlocks);
		const handle = (message) => {
			updateResumeSessionId(message, state, trace);
			if (turnInput.observe(message)) {
				return;
			}
			// With steering Claude can run a follow-up and report again; the
			// last result closes the DCC turn.
			if (message && message.type === "result") {
				terminalResult = message;
				return;
			}
			emit(message);
		};
		if (channel) {
			// Read until the turn is over, leaving the query open for the next.
			const reader = createQueryReader(q);
			const { ended } = await readTurn(reader, turnInput.over, handle);
			// A query that started without one of its servers is not kept:
			// the next turn starts fresh and tries that server again.
			const allAttached = !(mcpStatus?.failed?.length > 0);
			if (
				!ended &&
				allAttached &&
				terminalResult &&
				terminalResult.is_error !== true
			) {
				warm = { key, query: q, channel, reader };
			}
		} else {
			for await (const message of q) {
				handle(message);
			}
		}
	} catch (error) {
		warm = null;
		if (!terminalResult) {
			terminalResult = {
				type: "result",
				is_error: true,
				result: error instanceof Error ? error.message : String(error),
				session_id: state.resumeSessionId ?? null,
			};
		}
	} finally {
		if (state.activeTurnInput === turnInput) {
			state.activeTurnInput = null;
		}
		turnInput.close();
		if (warm) {
			state.warm.keep(warm);
		} else {
			channel?.end();
			try {
				q.close();
			} catch {
				// Ignore close failures during shutdown.
			}
		}
	}

	return (
		terminalResult ?? {
			type: "result",
			is_error: true,
			result: "Claude SDK query ended without a terminal result",
			session_id: state.resumeSessionId ?? null,
		}
	);
}

// A turn on the query the conversation's last turn left open: no new
// process, no MCP servers to attach again. The query is kept again when the
// turn ends cleanly; anything else closes it and the next turn starts fresh.
async function runKeptTurn(kept, { prompt, imageBlocks }, state, trace) {
	// The session was initialized by the turn that started the query.
	trace.sawInit = true;
	const turnInput = createTurnInput({ channel: kept.channel });
	state.activeTurnInput = turnInput;
	let terminalResult = null;
	let keep = false;
	try {
		turnInput.start(prompt, imageBlocks);
		const { ended } = await readTurn(kept.reader, turnInput.over, (message) => {
			updateResumeSessionId(message, state, trace);
			if (turnInput.observe(message)) {
				return;
			}
			if (message && message.type === "result") {
				terminalResult = message;
				return;
			}
			emit(message);
		});
		keep = !ended && terminalResult !== null && terminalResult.is_error !== true;
	} catch (error) {
		if (!terminalResult) {
			terminalResult = {
				type: "result",
				is_error: true,
				result: error instanceof Error ? error.message : String(error),
				session_id: state.resumeSessionId ?? null,
			};
		}
	} finally {
		if (state.activeTurnInput === turnInput) {
			state.activeTurnInput = null;
		}
		turnInput.close();
		if (keep) {
			state.warm.keep(kept);
		} else {
			closeWarmEntry(kept);
		}
	}
	return (
		terminalResult ?? {
			type: "result",
			is_error: true,
			result: "Claude SDK query ended without a terminal result",
			session_id: state.resumeSessionId ?? null,
		}
	);
}

// DCC records guidance only after this answer accepts it; a refusal means the
// turn is already finishing and DCC queues the text as a follow-up instead.
async function handleSteer(payload, state) {
	const requestId =
		typeof payload.requestId === "string" ? payload.requestId.trim() : "";
	const prompt = typeof payload.prompt === "string" ? payload.prompt.trim() : "";
	const turnInput = state.activeTurnInput;
	let accepted = false;
	try {
		if (requestId && prompt && turnInput?.canSteer()) {
			const imageBlocks = await promptImageBlocks(prompt);
			// Reading images yields, so the turn may have ended meanwhile.
			accepted =
				state.activeTurnInput === turnInput && turnInput.steer(prompt, imageBlocks);
		}
	} catch {
		accepted = false;
	}
	emit({ type: "dcc_steer_result", request_id: requestId, accepted });
}

async function main() {
	// The iOS Simulator for the app's Device panel (`device.mjs`).
	if (process.argv[2] === "device") {
		await runDevice();
		process.exit(0);
	}
	if (process.argv.includes("--version")) {
		process.stdout.write(`dcc-claude-sidecar ${SIDECAR_VERSION}\n`);
		return;
	}

	claudeBinPath = resolveClaudeExecutable();
	if (process.argv.includes("--resolve-cli")) {
		const { version } = readClaudeVersion();
		emit({ path: claudeBinPath, version: version.slice(0, 256) });
		return;
	}

	if (process.argv.includes("--auth-status")) {
		handleAuthStatus();
		return;
	}

	const nativeResumeId = initialNativeResumeId(process.env);
	const state = {
		resumeSessionId: nativeResumeId,
		resumeSessionAt: nativeResumeId ? initialNativeResumeAt(process.env) : null,
		nativeResumePending: nativeResumeId !== null,
		running: false,
		activeTurnPromise: null,
		activeTurnInput: null,
		pendingUserInputs: new Map(),
		pendingPermissions: new Map(),
		mcpProjection: normalizeDccMcpServers([]),
		// The query kept between the turns of a conversation DCC keeps warm.
		warm: createWarmSlot(),
	};

	const rl = readline.createInterface({
		input: process.stdin,
		crlfDelay: Infinity,
		terminal: false,
	});

	for await (const rawLine of rl) {
		const line = rawLine.trim();
		if (!line) {
			continue;
		}

		let payload;
		try {
			payload = JSON.parse(line);
		} catch {
			emit({
				type: "result",
				is_error: true,
				result: "invalid Claude sidecar input payload",
				session_id: state.resumeSessionId ?? null,
			});
			continue;
		}

		if (payload.type === "configure_mcp") {
			if (state.running) {
				emit({
					type: "result",
					is_error: true,
					result: "cannot reconfigure DCC MCP servers during an active turn",
					session_id: state.resumeSessionId ?? null,
				});
				continue;
			}
			try {
				state.mcpProjection = normalizeDccMcpServers(payload.servers);
				emit({
					type: "dcc_mcp_configured",
					servers: Object.keys(state.mcpProjection.servers),
				});
			} catch {
				state.mcpProjection = normalizeDccMcpServers([]);
				emit({
					type: "result",
					is_error: true,
					result: "invalid DCC MCP configuration",
					session_id: state.resumeSessionId ?? null,
				});
			}
			continue;
		}

		if (payload.type === "user_input_response") {
			const requestId =
				typeof payload.requestId === "string" ? payload.requestId.trim() : "";
			const pending = requestId ? state.pendingUserInputs.get(requestId) : null;
			if (!pending) {
				emit({
					type: "result",
					is_error: true,
					result: "unknown pending user input request",
					session_id: state.resumeSessionId ?? null,
				});
				continue;
			}
			pending.resolve(normalizeAnswerEntries(payload.answers));
			continue;
		}

		if (payload.type === "permission_response") {
			const requestId =
				typeof payload.requestId === "string" ? payload.requestId.trim() : "";
			const pending = requestId ? state.pendingPermissions.get(requestId) : null;
			if (!pending) {
				emit({
					type: "result",
					is_error: true,
					result: "unknown pending permission request",
					session_id: state.resumeSessionId ?? null,
				});
				continue;
			}
			if (typeof payload.message === "string" && payload.message.trim().length > 0) {
				(state.permissionMessages ??= new Map()).set(
					requestId,
					payload.message.trim().slice(0, 500),
				);
			}
			pending.resolve(
				typeof payload.behavior === "string" && payload.behavior.trim().length > 0
					? payload.behavior.trim()
					: "deny",
			);
			continue;
		}

		if (payload.type === "steer") {
			void handleSteer(payload, state);
			continue;
		}

		if (payload.type !== "input" || typeof payload.prompt !== "string") {
			emit({
				type: "result",
				is_error: true,
				result: "unsupported Claude sidecar message",
				session_id: state.resumeSessionId ?? null,
			});
			continue;
		}

		if (state.running) {
			emit({
				type: "result",
				is_error: true,
				result: "Claude sidecar already has an active turn",
				session_id: state.resumeSessionId ?? null,
			});
			continue;
		}

		state.running = true;
		state.activeTurnPromise = (async () => {
			let terminalResult;
			try {
				terminalResult = await runTurnWithNativeResume(payload, state, runTurn, {
					emit,
					getSessionInfo,
					cwd: process.cwd(),
				});
			} catch (error) {
				terminalResult = {
					type: "result",
					is_error: true,
					result:
						error instanceof Error ? error.message : String(error),
					session_id: state.resumeSessionId ?? null,
				};
			}
			finishTurn(state, terminalResult, emit);
		})();
	}
	// DCC closed the input: a query kept for a next turn has none coming.
	state.warm.drop();
}

main().catch((error) => {
	const diagnostic = error instanceof Error
		? (process.argv.includes("--resolve-cli") || process.argv.includes("--auth-status")
			? error.message
			: error.stack ?? error.message)
		: String(error);
	process.stderr.write(
		`[dcc-claude-sidecar] ${diagnostic}\n`,
	);
	process.exit(1);
});
