import { resolve, join } from "node:path";
import { call, callAsync, optional, registerCallback, releaseCallback } from "./bridge.js";
import { hostRuntime } from "./sdk_resources.js";
import { SessionManager, SettingsManager } from "./sdk_storage.js";
import { registerCustomTools } from "./sdk_tools.js";

function unsupported(member) {
	throw Object.assign(new Error(`${member} is not supported in pi-rust`), { code: "ERR_PI_UNSUPPORTED" });
}

function checkOptions(options, supported, prefix) {
	for (const key of Object.keys(options)) {
		if (options[key] !== undefined && !supported.includes(key)) unsupported(`${prefix}.${key}`);
	}
}

// Upstream reads a disposed session as it was; these keep their values from disposal.
const KEPT_AFTER_DISPOSE = ["sessionId", "sessionFile", "sessionName", "messages", "model", "thinkingLevel",
	"systemPrompt", "lastAssistantText", "sessionStats"];

function resourceOptions(loader) {
	if (!loader) return {};
	if (typeof loader._sdkOptions === "function") {
		const snapshot = loader._sdkOptions();
		return { ...snapshot, systemPrompt: snapshot.systemPrompt ?? "" };
	}
	for (const [method, key] of [["getSkills", "skills"], ["getPrompts", "prompts"], ["getAgentsFiles", "agentsFiles"], ["getExtensions", "extensions"]]) {
		const result = loader[method]?.();
		const entries = Array.isArray(result) ? result : result?.[key];
		if (entries?.length) unsupported(`createAgentSession.resourceLoader.${method}`);
	}
	return { systemPrompt: loader.getSystemPrompt?.() ?? "", appendSystemPrompt: loader.getAppendSystemPrompt?.() ?? [] };
}

// Apply a parser edit or a change to a provider-supplied argument object.
function applyArgumentsChange(block, { op, path, value, text }) {
	// Tool arguments only expose an object root, even for malformed JSON.
	if (!path.length) {
		if (op === "set") block.arguments = value && typeof value === "object" && !Array.isArray(value) ? value : {};
		return;
	}
	if (typeof path[0] !== "string") return;
	let parent = block.arguments;
	for (let i = 0; i < path.length; i++) {
		if (!parent || typeof parent !== "object") return;
		if (Array.isArray(parent) !== (typeof path[i] === "number")) return;
		if (Array.isArray(parent) && path[i] > parent.length) return;
		if (i === path.length - 1) break;
		if (!Object.hasOwn(parent, path[i])) return;
		parent = parent[path[i]];
	}
	const key = path.at(-1);
	if (op === "set") {
		// JSON keys such as __proto__ are ordinary data, not setters.
		Object.defineProperty(parent, key, { value, writable: true, enumerable: true, configurable: true });
	} else if (op === "append" && Object.hasOwn(parent, key) && typeof parent[key] === "string") {
		parent[key] += text;
	} else if (op === "pop" && Object.hasOwn(parent, key) && Array.isArray(parent[key])) {
		parent[key].pop();
	} else if (op === "delete") {
		delete parent[key];
	}
}

// Upstream ignores option keys it does not define, such as the `modelRegistry` that extensions pass
// for older pi versions.
export async function createAgentSession(options = {}) {
	const modelRuntimeId = options.modelRuntime?._sdkRuntimeId;
	if (options.modelRuntime && typeof modelRuntimeId !== "number") unsupported("createAgentSession.modelRuntime");
	if (options.tools?.some((tool) => typeof tool !== "string")) unsupported("createAgentSession.tools.definition");
	if (options.systemPrompt !== undefined && typeof options.systemPrompt !== "string") {
		throw new TypeError("createAgentSession.systemPrompt must be a string");
	}
	const cwd = resolve(options.cwd ?? options.sessionManager?.getCwd() ?? process.cwd());
	const agentDir = resolve(options.agentDir ?? call("config.info").agentDir);
	const directoryName = `--${cwd.replace(/^[/\\]/, "").replace(/[/\\:]/g, "-")}--`;
	const sessionManager = options.sessionManager ?? SessionManager.create(cwd, join(agentDir, "sessions", directoryName));
	const loader = options.resourceLoader;
	const resources = resourceOptions(loader);
	const settingsManager = options.settingsManager ?? SettingsManager.create(cwd, agentDir);
	if (!sessionManager._sdkId) unsupported("createAgentSession.sessionManager");
	if (!settingsManager._sdkId) unsupported("createAgentSession.settingsManager");
	if (options.systemPrompt !== undefined && resources.resourceLoaderId !== undefined) {
		unsupported("createAgentSession.systemPrompt with a DefaultResourceLoader");
	}
	if (options.systemPrompt !== undefined) resources.systemPrompt = options.systemPrompt;
	const customTools = registerCustomTools(options.customTools ?? []);
	let result;
	try {
		result = await callAsync("sdk.create", {
			cwd, agentDir, model: options.model, thinkingLevel: options.thinkingLevel, scopedModels: options.scopedModels,
			tools: options.tools, excludeTools: options.excludeTools, noTools: options.noTools,
			customTools: customTools.descriptors, sessionManagerId: sessionManager._sdkId,
			settingsManagerId: settingsManager._sdkId, resources, modelRuntimeId,
			sessionStartEvent: options.sessionStartEvent,
		});
	} catch (error) {
		customTools.release();
		throw error;
	}
	const binding = resources.resourceLoaderId !== undefined ? loader._sdkBind(result.target) : undefined;
	const listeners = [];
	let disposed = false;
	let events;
	let onError;
	let gate;
	let kept;
	const assertActive = () => {
		if (disposed) throw new Error("AgentSession has been disposed");
	};
	const read = (member) => {
		if (disposed && Object.hasOwn(kept, member)) return kept[member];
		assertActive();
		return optional(call("sdk.read", result.id, member));
	};
	const control = (name, ...args) => {
		assertActive();
		return optional(call("sdk.control", result.id, name, ...args));
	};
	const run = (name, ...args) => {
		assertActive();
		return callAsync(`sdk.${name}`, result.id, ...args).then(optional);
	};
	const persist = (options) => options?.persist === true;
	let streamingMessage;
	const mirrorMessageUpdate = (event) => {
		if (event.type === "message_end") streamingMessage = undefined;
		if (event.type !== "message_update") return event;
		const update = event.assistantMessageEvent;
		if (event.message) {
			streamingMessage = event.message;
		} else if (streamingMessage) {
			if (event.meta) {
				for (const key of Object.keys(streamingMessage)) {
					if (key !== "role" && key !== "content" && !(key in event.meta)) delete streamingMessage[key];
				}
				Object.assign(streamingMessage, event.meta);
			}
			const block = streamingMessage.content?.[update.contentIndex];
			if (block) {
				if (update.type === "text_delta") block.text += update.delta;
				else if (update.type === "thinking_delta") block.thinking += update.delta;
				else if (update.type === "toolcall_delta" && Array.isArray(event.argumentsChanges)) {
					for (const change of event.argumentsChanges) applyArgumentsChange(block, change);
				}
			}
		}
		if (!streamingMessage) return event;
		const message = streamingMessage;
		const assistantMessageEvent = update.type === "done" ? { ...update, message }
			: update.type === "error" ? { ...update, error: message }
			: { ...update, partial: message };
		return { type: "message_update", message: { ...message }, assistantMessageEvent };
	};
	const stopEvents = () => {
		if (events === undefined) return;
		if (!disposed) call("sdk.control", result.id, "unsubscribe");
		releaseCallback(events);
		events = undefined;
		streamingMessage = undefined;
	};
	// Upstream `Agent` members a session owner sets or reads; `streamFunction` stays unset.
	const agent = {
		get beforeToolCall() { return gate?.hook; },
		set beforeToolCall(hook) {
			assertActive();
			if (hook != null && typeof hook !== "function") throw new TypeError("Agent.beforeToolCall must be a function");
			const previous = gate;
			gate = hook ? { hook, key: registerCallback(async (call) => {
				const context = { ...call, get context() {
					const state = read("state");
					return { systemPrompt: state.systemPrompt, messages: state.messages, tools: state.tools };
				} };
				const answer = await hook(context);
				return { block: answer?.block === true, reason: answer?.reason, terminate: answer?.terminate === true, args: context.args };
			}) } : undefined;
			control("setBeforeToolCall", gate?.key ?? null);
			if (previous) releaseCallback(previous.key);
		},
		hasQueuedMessages: () => read("pendingMessageCount") > 0,
	};
	// Members pi-rust does not support are absent, so `typeof` and `?.` probes work as on older pi.
	const session = {
		sessionManager,
		settingsManager,
		get messages() { return read("messages"); },
		get model() { return read("model"); },
		get thinkingLevel() { return read("thinkingLevel"); },
		get scopedModels() { return read("scopedModels"); },
		get isStreaming() { return read("isStreaming"); },
		get isIdle() { return read("isIdle"); },
		get isCompacting() { return read("isCompacting"); },
		get sessionId() { return read("sessionId"); },
		get sessionFile() { return read("sessionFile"); },
		get sessionName() { return read("sessionName"); },
		get systemPrompt() { return read("systemPrompt"); },
		get state() {
			const state = read("state");
			return { ...state, pendingToolCalls: new Set(state.pendingToolCalls) };
		},
		get routedModel() { return read("routedModel"); },
		get pendingMessageCount() { return read("pendingMessageCount"); },
		get steeringMode() { return read("steeringMode"); },
		get followUpMode() { return read("followUpMode"); },
		get autoCompactionEnabled() { return read("autoCompactionEnabled"); },
		get retryAttempt() { return read("retryAttempt"); },
		get isRetrying() { return read("isRetrying"); },
		get autoRetryEnabled() { return read("autoRetryEnabled"); },
		get isBashRunning() { return read("isBashRunning"); },
		get hasPendingBashMessages() { return read("hasPendingBashMessages"); },
		getContextUsage: () => read("contextUsage"),
		getSteeringMessages: () => read("steeringMessages"),
		getFollowUpMessages: () => read("followUpMessages"),
		getAvailableThinkingLevels: () => read("availableThinkingLevels"),
		supportsThinking: () => read("supportsThinking"),
		getSessionStats: () => read("sessionStats"),
		getUserMessagesForForking: () => read("userMessagesForForking"),
		getLastAssistantText: () => read("lastAssistantText"),
		getActiveToolNames: () => read("activeToolNames"),
		getCallableToolNames: () => read("callableToolNames"),
		getAllTools: () => read("allTools"),
		getToolDefinition: (name) => control("toolDefinition", name),
		agent,
		modelRuntime: options.modelRuntime ?? hostRuntime(),
		hasExtensionHandlers: (eventType) => control("hasExtensionHandlers", eventType),
		// The runner of the extensions `bindExtensions` binds; these two members only.
		extensionRunner: {
			hasHandlers: (eventType) => control("hasExtensionHandlers", eventType),
			emit: (event) => run("emitExtensionEvent", event),
		},
		subscribe(listener) {
			assertActive();
			if (typeof listener !== "function") throw new TypeError("Expected a session event listener");
			listeners.push(listener);
			if (events === undefined) {
				events = registerCallback((event) => {
					const mirrored = mirrorMessageUpdate(event);
					for (const each of [...listeners]) each(mirrored);
				});
				control("subscribe", events);
			}
			return () => {
				const index = listeners.indexOf(listener);
				if (index !== -1) listeners.splice(index, 1);
				if (listeners.length === 0) stopEvents();
			};
		},
		async prompt(text, promptOptions = {}) {
			checkOptions(promptOptions, ["images", "expandPromptTemplates", "source", "streamingBehavior"], "AgentSession.prompt");
			const behavior = promptOptions.streamingBehavior;
			const streamingBehavior = behavior ? (behavior === "followUp" ? "followUp" : "steer") : undefined;
			await run("prompt", text, { ...promptOptions, streamingBehavior });
		},
		steer(text, images, queueOptions = {}) { return run("steer", text, images ?? null, queueOptions); },
		followUp(text, images, queueOptions = {}) { return run("followUp", text, images ?? null, queueOptions); },
		clearQueue: () => control("clearQueue"),
		async abort() { await run("abort"); },
		async bindExtensions(bindings = {}) {
			checkOptions(bindings, ["mode", "onError"], "AgentSession.bindExtensions");
			if (bindings.onError !== undefined && typeof bindings.onError !== "function") {
				throw new TypeError("AgentSession.bindExtensions onError must be a function");
			}
			assertActive();
			if (onError !== undefined) releaseCallback(onError);
			onError = bindings.onError ? registerCallback((report) => bindings.onError(report)) : undefined;
			await run("bindExtensions", bindings.mode ?? "print", onError ?? null);
		},
		async waitForIdle() { await run("waitForIdle"); },
		async setModel(model, modelOptions) { await run("setModel", model, persist(modelOptions)); },
		async cycleModel(direction = "forward", modelOptions) { return control("cycleModel", direction, persist(modelOptions)); },
		setThinkingLevel(level, modelOptions) { control("setThinkingLevel", level, persist(modelOptions)); },
		cycleThinkingLevel: (modelOptions) => control("cycleThinkingLevel", persist(modelOptions)),
		setScopedModels(scopedModels) { control("setScopedModels", scopedModels); },
		setSteeringMode(mode) { control("setSteeringMode", mode); },
		setFollowUpMode(mode) { control("setFollowUpMode", mode); },
		compact: (customInstructions) => run("compact", customInstructions ?? null),
		abortCompaction() { control("abortCompaction"); },
		abortBranchSummary() { control("abortBranchSummary"); },
		setAutoCompactionEnabled(enabled) { control("setAutoCompactionEnabled", enabled === true); },
		abortRetry() { control("abortRetry"); },
		setAutoRetryEnabled(enabled) { control("setAutoRetryEnabled", enabled === true); },
		setCacheWarmingMode(mode) { control("setCacheWarmingMode", mode); },
		abortBash() { control("abortBash"); },
		setSessionName(name) { control("setSessionName", name); },
		refreshContext() { control("refreshContext"); },
		setActiveToolsByName(names) { control("setActiveToolsByName", names); },
		exportToJsonl: (outputPath) => control("exportToJsonl", outputPath ?? null),
		async exportToHtml(outputPath, exportOptions = {}) {
			checkOptions(exportOptions, [], "AgentSession.exportToHtml");
			return control("exportToHtml", outputPath ?? null);
		},
		dispose() {
			if (disposed) return;
			kept = {};
			for (const member of KEPT_AFTER_DISPOSE) {
				try { kept[member] = read(member); } catch {} // The runner may have dropped the session already.
			}
			call("sdk.dispose", result.id);
			disposed = true;
			listeners.length = 0;
			stopEvents();
			if (onError !== undefined) releaseCallback(onError);
			if (gate !== undefined) releaseCallback(gate.key);
			binding?.release();
			customTools.release();
		},
	};
	const extensionsResult = binding ? loader.getExtensions() : {
		extensions: [], errors: [],
		get runtime() { unsupported("createAgentSession.extensionsResult.runtime"); },
	};
	return { session, extensionsResult, modelFallbackMessage: optional(result.modelFallbackMessage) };
}
