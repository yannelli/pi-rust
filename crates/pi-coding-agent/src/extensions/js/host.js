// Entry point Rust imports: loads extensions and exposes the runner, tools, commands, renderers,
// providers, and virtual models to the Rust extension host through `createHost()`.
import { createEventBus, createExtension, createExtensionAPI, createRuntime } from "./api.js";
import * as bridge from "./bridge.js";
import { call, callAsync, errorMessage, optional, registerCallback, releaseCallback, signalFor, streamEvents } from "./bridge.js";
import { hasSelectorPatch, renderPatchedComponent, syncMessagePatches } from "./component_patches.js";
import { builtinRenderer, isBuiltinRenderer } from "./builtin_render.js";
import { nativeFactory } from "./native.js";
import { nativeCallbacks, setHostRuntime } from "./native_provider.js";
import { Runner } from "./runner.js";
import { apiProviders } from "./ai.js";
import { groupScope, parentOps } from "./sdk_extensions.js";
import { childOps, plain } from "./sdk_mirror.js";
import { customToolCall } from "./sdk_tools.js";
import { routeStderr } from "./stderr_route.js";
import { sessionStream } from "./stream.js";
import { currentTheme } from "./theme.js";
import * as ui from "./ui.js";
import { setTranscriptHost } from "./transcript.js";
import { planTranscript, transcriptAction, transcriptViews } from "./transcript_view.js";
import { keyHint, keyText } from "../pi-coding-agent/src/modes/interactive/components/keybinding-hints.ts";

export function toolDescriptor(definition, sourceInfo, extensionPath) {
	return {
		name: definition.name,
		label: definition.label ?? definition.name,
		description: definition.description ?? "",
		parameters: definition.parameters,
		promptSnippet: definition.promptSnippet,
		promptGuidelines: definition.promptGuidelines,
		constrainedSampling: definition.constrainedSampling,
		renderShell: definition.renderShell,
		outputSchema: definition.outputSchema,
		exposure: definition.exposure,
		namespace: definition.namespace,
		annotations: definition.annotations,
		defaultActive: definition.defaultActive,
		executionMode: definition.executionMode,
		hasPrepareArguments: typeof definition.prepareArguments === "function",
		hasPrepareLoadout: typeof definition.prepareLoadout === "function",
		hasReachesTools: typeof definition.reachesTools === "function",
		hasDirectCallError: typeof definition.directCallError === "function",
		hasRenderCall: typeof definition.renderCall === "function",
		hasRenderResult: typeof definition.renderResult === "function",
		sourceInfo,
		extensionPath,
		native: definition._piNative,
	};
}

/** The loadout `prepareLoadout` and `directCallError` get: the data Rust sends, with upstream's accessor methods. */
export function loadoutView(loadout) {
	return {
		...loadout,
		getExposure: (tool) => loadout.exposures?.[tool] ?? "direct",
		getNamespace: (tool) => loadout.namespaces?.[tool],
		getPromptGuidelines: (tool) => loadout.guidelines?.[tool] ?? [],
	};
}

function normalizeToolResult(result) {
	if (!result || typeof result !== "object") return { content: [] };
	return { ...result, content: Array.isArray(result.content) ? result.content : [] };
}

/** Provider and virtual model callbacks of `runtime`: a host's own, or an SDK factory group's. */
function modelCallbacks(runtime, createContext) {
	return {
		...nativeCallbacks(runtime),
		async providerStream(name, model, context, options, sink) {
			const provider = runtime.providers.get(name)?.config;
			if (!provider?.streamSimple) throw new Error(`Provider ${name} has no streamSimple`);
			const stream = provider.streamSimple(model, context, { ...options, signal: signalFor(options.signal) });
			const send = streamEvents(sink);
			try {
				for await (const event of stream) send(event);
			} finally {
				send.flush();
			}
			return null;
		},
		async providerRefreshModels(name, context) {
			const provider = runtime.providers.get(name)?.config;
			if (typeof provider?.refreshModels !== "function") throw new Error(`Provider ${name} has no refreshModels`);
			const signal = signalFor(context.signal);
			return (await provider.refreshModels({ ...context, signal, publish: async ({ update }) => (update?.(), true) })) ?? [];
		},
		async providerModifyModels(name, models, credential) {
			const modify = runtime.providers.get(name)?.config.oauth?.modifyModels;
			if (typeof modify !== "function") throw new Error(`Provider ${name} has no OAuth modifyModels`);
			return modify(models, credential);
		},
		async providerImages(name, api, model, context, options) {
			const implementation = runtime.providers.get(name)?.config.images?.[api];
			if (!implementation) throw new Error(`Provider ${name} has no image implementation for "${api}"`);
			return implementation.generateImages(model, context, { ...options, signal: signalFor(options.signal) });
		},
		async providerClassify(name, api, model, context, options) {
			const implementation = runtime.providers.get(name)?.config.classifiers?.[api];
			if (!implementation) throw new Error(`Provider ${name} has no classifier implementation for "${api}"`);
			return implementation.classify(model, context, { ...options, signal: signalFor(options.signal) });
		},
		async providerHeaders(name, model) {
			const headers = runtime.providers.get(name)?.config.headers;
			return typeof headers === "function" ? await headers(model) : headers;
		},
		async oauth(name, method, args) {
			const oauth = runtime.providers.get(name)?.config.oauth;
			if (!oauth?.[method]) throw new Error(`Provider ${name} has no OAuth ${method}`);
			if (method === "login") return await oauth.login(loginCallbacks(args[0]));
			return await oauth[method](...args);
		},
		async route(key, request) {
			const entry = runtime.virtualModels.get(key);
			if (!entry) throw new Error(`Virtual model ${key} is not registered`);
			const signal = signalFor(request.signal);
			return await entry.definition.route({ ...request, signal }, createContext());
		},
	};
}

export function createHost(config) {
	let dirty = false;
	let scheduled = false;
	const runtime = createRuntime(
		(immediate) => {
			dirty = true;
			if (immediate) host.flush();
			else if (!scheduled) {
				scheduled = true;
				queueMicrotask(() => {
					scheduled = false;
					host.flush();
				});
			}
		},
		() => host.flush(),
	);
	setHostRuntime(runtime);
	const runner = new Runner(runtime, sessionStream);
	const eventBus = createEventBus();
	let loading;
	// Upstream `setupCli` replaces `process.emitWarning` with a no-op in the process extensions run
	// in, so warnings such as `node:sqlite`'s ExperimentalWarning never reach the terminal.
	process.emitWarning = () => {};
	routeStderr(() => (loading ? [...runner.extensions, loading] : runner.extensions));

	/** Drop tools of a native extension whose child exited; Rust removes them from the session. */
	const forgetTools = (extension, names) => {
		for (const name of names) extension.tools.delete(name);
		runtime.markChanged(true);
	};

	const findTool = (name) => {
		for (const ext of runner.extensions) {
			const tool = ext.tools.get(name);
			if (tool) return tool.definition;
		}
		return undefined;
	};
	runtime.findToolDefinition = findTool;

	const resolveCommands = () => {
		const commands = runner.extensions.flatMap((ext) => [...ext.commands.values()]);
		const counts = new Map();
		for (const command of commands) counts.set(command.name, (counts.get(command.name) ?? 0) + 1);
		const seen = new Map();
		const taken = new Set();
		return commands.map((command) => {
			const occurrence = (seen.get(command.name) ?? 0) + 1;
			seen.set(command.name, occurrence);
			let invocationName = counts.get(command.name) > 1 ? `${command.name}:${occurrence}` : command.name;
			let suffix = occurrence;
			while (taken.has(invocationName)) invocationName = `${command.name}:${++suffix}`;
			taken.add(invocationName);
			return { ...command, invocationName };
		});
	};

	const firstPerName = (key) => {
		const all = new Map();
		for (const ext of runner.extensions) {
			for (const [name, value] of ext[key]) if (!all.has(name)) all.set(name, value);
		}
		return all;
	};

	// A JS resolver can start or stop claiming tools when its extension reads or edits settings.
	const refreshRenderers = (command) => {
		syncMessagePatches();
		const changed = runner.extensions.some((ext) =>
			!ext.native && ext.toolRenderers.length && (!command || ext.commands.get(command.name)?.handler === command.handler)
		);
		if (changed) call("ui.refreshToolRenderers");
	};

	// Each pass offers only discovered files. Keep their original slots and source metadata.
	const prepare = async (entries, loaders, flags, errors) => {
		const factories = new Map();
		const pending = new Set(entries.filter(e => !e.native).map(e => e.resolvedPath));
		for (const path of loaders) pending.delete(path);
		for (const path of loaders) {
			try {
				const { loadExtensions } = await import(path);
				if (!loadExtensions) continue;
				const result = await loadExtensions([...pending], { flags: { ...flags }, agentDir: call("config.info").agentDir });
				if (result == null) continue;
				if (!(result instanceof Map)) throw new TypeError("loadExtensions must return a Map");
				for (const file of pending) {
					const factory = result.get(file);
					if (typeof factory !== "function") continue;
					factories.set(file, factory);
					pending.delete(file);
				}
			} catch (error) {
				errors.push({ path, error: `Extension loader failed: ${errorMessage(error)}` });
			}
		}
		if (pending.size) call("prefetch", [...pending]);
		return factories;
	};

	const host = {
		runner,
		/** Load extension files in order; failures are collected, not thrown. */
		async load(entries, loaders, flags) {
			// Upstream installs the app keybindings at startup; component key hints read them.
			ui.appKeybindings();
			const errors = [];
			const factories = loaders && await prepare(entries, loaders, flags, errors);
			for (const entry of entries) {
				loading = { path: entry.path, resolvedPath: entry.resolvedPath };
				try {
					const native = entry.native && { ...entry.native, extensionPath: entry.path };
					const supplied = native ? nativeFactory(native) : factories?.get(entry.resolvedPath);
					const module = supplied ? { default: supplied } : await import(entry.resolvedPath);
					call("timing", `${entry.path} module import`);
					const factory = typeof module.default === "function" ? module.default : module;
					if (typeof factory !== "function") {
						errors.push({ path: entry.path, error: `Extension does not export a valid factory function: ${entry.path}` });
						continue;
					}
					const extension = createExtension(entry.path, entry.resolvedPath, entry.sourceInfo);
					if (native) {
						extension.native = true;
						native.forgetTools = (names) => forgetTools(extension, names);
					}
					const load = createExtensionAPI(extension, runtime, config.cwd, eventBus);
					try {
						await factory(load.api);
						load.commit();
					} catch (error) {
						load.discard();
						throw error;
					}
					call("timing", `${entry.path} factory`);
					runner.extensions.push(extension);
				} catch (error) {
					errors.push({ path: entry.path, error: `Failed to load extension: ${errorMessage(error)}` });
				}
			}
			loading = undefined;
			dirty = true;
			host.flush();
			return errors;
		},
		/** Order the extensions as `paths`, after inline ones. What they registered stays. */
		order(paths) {
			const order = new Map(paths.map((path, index) => [path, index]));
			const position = (extension) => order.get(extension.path) ?? -1;
			runner.extensions.sort((a, b) => position(a) - position(b));
			dirty = true;
			host.flush();
		},
		/** Upstream `detectExtensionConflicts`. A tool of another extension replaces a built-in one instead. */
		conflicts() {
			const conflicts = [];
			const owners = { tools: new Map(), flags: new Map() };
			for (const extension of runner.extensions) {
				if (extension.path.startsWith("builtin:")) continue;
				for (const kind of ["tools", "flags"]) {
					for (const name of extension[kind].keys()) {
						const owner = owners[kind].get(name);
						if (owner && owner !== extension.path) {
							const label = kind === "tools" ? `Tool "${name}"` : `Flag "--${name}"`;
							conflicts.push({ path: extension.path, error: `${label} conflicts with ${owner}` });
						} else owners[kind].set(name, extension.path);
					}
				}
			}
			return conflicts;
		},
		bindModels: () => runtime.bindModels(),
		contextProvider: (method, name, config) => plain(runtime.contextProvider(method, name, config), method) ?? null,
		flagValues: () => Object.fromEntries(runtime.flagValues),
		bind() {
			runtime.bind();
			syncMessagePatches();
			dirty = true;
			host.flush();
		},
		/** Send the registry snapshot to Rust when registrations changed. */
		flush() {
			if (!dirty) return;
			dirty = false;
			const tools = [];
			const seenTools = new Set();
			for (const ext of runner.extensions) {
				for (const tool of ext.tools.values()) {
					if (seenTools.has(tool.definition.name)) continue;
					seenTools.add(tool.definition.name);
					tools.push(toolDescriptor(tool.definition, tool.sourceInfo, ext.path));
				}
			}
			const flags = [...firstPerName("flags").values()].map(({ name, description, type, extensionPath }) => ({
				name,
				description,
				type,
				default: runtime.flagValues.get(name),
				extensionPath,
			}));
			call("registry", {
				handlers: runner.handlerTypes(),
				tools,
				commands: resolveCommands().map((command) => ({
					name: command.name,
					invocationName: command.invocationName,
					description: command.description,
					sourceInfo: command.sourceInfo,
					hasCompletions: typeof command.getArgumentCompletions === "function",
				})),
				flags,
				shortcuts: runner.extensions.flatMap((ext) =>
					[...ext.shortcuts.values()].map(({ shortcut, description, extensionPath, when }) => ({ shortcut, description, extensionPath, when })),
				),
				messageRenderers: [...firstPerName("messageRenderers").keys()],
				entryRenderers: [...firstPerName("entryRenderers").keys()],
				transcriptViews: [...transcriptViews(runner).keys()],
				toolRenderers: runner.extensions.reduce((count, ext) => count + ext.toolRenderers.length, 0),
				toolResultExpanders: runner.extensions.reduce((count, ext) => count + ext.toolResultExpanders.length, 0),
				markdownTransformers: runner.extensions.filter((ext) => ext.markdownTransformer).length,
				markdownSurfaces: [...new Set(runner.extensions.flatMap(ext => [...(ext.markdownSurfaces ?? [])]))],
				extensions: runner.extensions.map((ext) => ({ path: ext.path, sourceInfo: ext.sourceInfo })),
			});
		},
		hasHandlers: (type) => runner.hasHandlers(type),
		async emit(event) {
			const result = await runner.emit(typeof event.signal === "number" ? { ...event, signal: signalFor(event.signal) } : event);
			if (event.type === "session_start") refreshRenderers();
			return result;
		},
		emitToolCall: (event) => runner.emitToolCall(event),
		emitToolResult: (event) => runner.emitToolResult(event),
		emitMessageEnd: (event, entryId) => runner.emitMessageEnd(event, optional(entryId)),
		emitMessageUpdate: (update) => runner.emitMessageUpdate(update),
		emitMessageDelta: (type, contentIndex, delta, meta, args) => runner.emitMessageDelta(type, contentIndex, delta, meta, args),
		emitMessageDisplay: (event) => runner.emitMessageDisplay(event),
		emitContext: (messages) => runner.emitContext(messages),
		emitBeforeProviderRequest: (payload) => runner.emitBeforeProviderRequest(payload),
		emitBeforeProviderHeaders: (headers) => runner.emitBeforeProviderHeaders(headers),
		emitBeforeProviderAuth: (event) => runner.emitBeforeProviderAuth(event),
		emitBeforeAgentStart: (prompt, images, options) => runner.emitBeforeAgentStart(prompt, optional(images), options),
		emitResourcesDiscover: (cwd, reason) => runner.emitResourcesDiscover(cwd, reason),
		emitInput: (text, images, source, behavior) => runner.emitInput(text, optional(images), source, optional(behavior)),
		emitCacheWarmingDecision: (event) => runner.emitCacheWarmingDecision(event),
		emitPromptExpansion: (event) => runner.emitPromptExpansion(event),
		emitBoundary: (event) => runner.emitBoundary(event),
		async emitUserBash(event) {
			const result = await runner.emitUserBash(event);
			if (result?.operations) {
				const operations = result.operations;
				return { operations: registerCallback((command, cwd, options) => runOperations(operations, command, cwd, options)) };
			}
			return result;
		},
		emitMcpElicitation: (event) => runner.emitMcpElicitation(event),
		emitMcpElicitationResult: (event) => runner.emitMcpElicitationResult(event),
		async emitProjectTrust(cwd) {
			const ctx = runner.createContext();
			return runner.emitProjectTrust({ type: "project_trust", cwd }, ctx);
		},
		async executeTool(name, toolCallId, params, signal, updateKey) {
			const tool = findTool(name);
			if (!tool) throw new Error(`Tool ${name} is not registered`);
			const abort = signalFor(signal);
			const update = (partial) => call("tool.update", updateKey, normalizeToolResult(partial));
			const onUpdate = updateKey ? Object.assign(update, { updateKey }) : undefined;
			const ctx = runner.createToolContext(toolCallId, abort);
			return normalizeToolResult(await tool.execute(toolCallId, params, abort, onUpdate, ctx));
		},
		sdkTool: (key, target, method, ...args) => customToolCall(runner, key, target, method, ...args),
		prepareArguments: (name, args) => findTool(name)?.prepareArguments?.(args) ?? args,
		reachesTools: (name, input) => findTool(name)?.reachesTools?.(input) ?? [],
		prepareLoadout: (name, loadout) => findTool(name)?.prepareLoadout?.(loadoutView(loadout)) ?? null,
		directCallError: (name, toolName, loadout) => findTool(name)?.directCallError?.(toolName, loadoutView(loadout)) ?? null,
		async runCommand(name, args) {
			const command = resolveCommands().find((candidate) => candidate.invocationName === name);
			if (!command) return false;
			try {
				await command.handler(args, runner.createCommandContext());
			} catch (error) {
				runner.emitError({ extensionPath: `command:${name}`, event: "command", error: errorMessage(error) });
			}
			refreshRenderers(command);
			return true;
		},
		async commandCompletions(name, prefix) {
			const command = resolveCommands().find((candidate) => candidate.invocationName === name);
			const items = await command?.getArgumentCompletions?.(prefix);
			return Array.isArray(items) ? items : null;
		},
		async runShortcut(extensionPath, shortcut) {
			const ext = runner.extensions.find((candidate) => candidate.path === extensionPath);
			const entry = ext?.shortcuts.get(shortcut);
			if (!entry) return false;
			try {
				await entry.handler(runner.createContext());
			} catch (error) {
				runner.emitError({ extensionPath, event: "shortcut", error: errorMessage(error) });
			}
			return true;
		},
		setFlag(name, value) {
			runtime.flagValues.set(name, value);
		},
		invalidate: (message) => runner.invalidate(optional(message)),
		abortSignal: bridge.abortSignal,
		releaseSignal: bridge.releaseSignal,
		invokeCallback: (key, ...args) => bridge.invokeCallback(key, ...args),
		/** SDK resource loader calls: a child host's mirrors and bus, or this host's factories. */
		sdk: (name, ...args) => (childOps[name] ? childOps[name]({ runner, runtime, eventBus }, ...args) : parentOps[name](...args)),
		releaseCallback: (key) => releaseCallback(key),
		async apiStream(api, model, context, options, sink) {
			const provider = apiProviders.get(api)?.provider;
			if (!provider) throw new Error(`No provider registered for API: ${api}`);
			const stream = provider.streamSimple(model, context, { ...options, signal: signalFor(options.signal) });
			const send = streamEvents(sink);
			try {
				for await (const event of stream) send(event);
			} finally {
				send.flush();
			}
			return null;
		},
		...modelCallbacks(runtime, () => runner.createContext()),
		groupCallback: (group, method, ...args) => modelCallbacks(...groupScope(group))[method](...args),
		planTranscript: (request, skip) => planTranscript(runner, request, skip),
		transcriptAction: (owner, event) => transcriptAction(runner, owner, event),
		createComponent: ui.createComponent,
		componentFeatures(component) {
			return {
				handleInput: typeof component.handleInput === "function",
				handleMouse: typeof component.handleMouse === "function",
				clicksOnly: component.__piClicksOnly === true,
				focused: "focused" in component,
				wantsKeyRelease: "wantsKeyRelease" in component,
			};
		},
		componentWantsRelease: component => Boolean(component.wantsKeyRelease),
		componentMouse(component, event) {
			const response = component.handleMouse(event);
			if (!response) return null;
			// Forwarded targets can contain live components and the entire TUI.
			const { handled, capture, focus, render } = response;
			return { handled, capture, focus, render };
		},
		autocompleteChain: ui.autocompleteChain,
		autocomplete: ui.autocomplete,
		setEditorAutocomplete: ui.setEditorAutocomplete,
		getEditorDraft: ui.getEditorDraft,
		setEditorDraft: ui.setEditorDraft,
		terminalInput: ui.terminalInput,
		hasSelectorPatch,
		renderPatchedComponent(input, width) {
			return renderPatchedComponent(input, width, host.transformMarkdown);
		},
		renderMessage(customType, message, options) {
			const renderer = firstPerName("messageRenderers").get(customType);
			return renderer ? (renderer(message, { ...options, keyText, keyHint }, currentTheme()) ?? null) : null;
		},
		renderEntry(customType, entry, options) {
			const renderer = firstPerName("entryRenderers").get(customType);
			return renderer ? (renderer(entry, { ...options, keyText, keyHint }, currentTheme()) ?? null) : null;
		},
		/** Renderers of calls to `toolName`: extension resolvers in load order, then the tool's own. */
		toolRenderers(toolName) {
			const resolvers = runner.extensions.flatMap((ext) => ext.toolRenderers);
			const base = () => {
				const tool = findTool(toolName);
				if (tool) return { renderShell: tool.renderShell, renderCall: tool.renderCall, renderResult: tool.renderResult };
				return resolvers.length ? builtinRenderer(toolName) : undefined;
			};
			const resolve = (index) => (index < resolvers.length ? resolvers[index](toolName, () => resolve(index + 1)) : base());
			return resolve(0) ?? null;
		},
		/** Which renderers `toolName` has: `{ call, result, shell }`, or null. */
		toolRendererInfo(toolName) {
			const renderers = host.toolRenderers(toolName);
			if (isBuiltinRenderer(renderers) || (!renderers?.renderCall && !renderers?.renderResult)) return null;
			return { call: Boolean(renderers.renderCall), result: Boolean(renderers.renderResult), shell: renderers.renderShell ?? "default" };
		},
		renderToolCall(toolName, args, context) {
			const render = host.toolRenderers(toolName)?.renderCall;
			if (!render) return null;
			const [ctx, keep] = toolRenderContext(context, "call");
			return keep(render(args, currentTheme(), ctx));
		},
		renderToolResult(toolName, result, options, context) {
			const render = host.toolRenderers(toolName)?.renderResult;
			if (!render) return null;
			const [ctx, keep] = toolRenderContext(context, "result");
			return keep(render(result, options, currentTheme(), ctx));
		},
		/** The first expander, in load order, that shows `result` of `toolName` when expanded. */
		toolResultExpander(toolName, result) {
			for (const expander of runner.extensions.flatMap((ext) => ext.toolResultExpanders)) {
				const found = expander(toolName, result);
				if (found && typeof found.render === "function") return found;
			}
			return null;
		},
		/** `{ maxHeight }` of the expander of `result`, or null. */
		toolResultExpansion(toolName, result) {
			const found = host.toolResultExpander(toolName, result);
			if (!found) return null;
			const maxHeight = Number(found.maxHeight);
			return { maxHeight: Number.isFinite(maxHeight) && maxHeight > 0 ? Math.floor(maxHeight) : 0 };
		},
		renderToolResultExpanded(toolName, result, options, context) {
			const found = host.toolResultExpander(toolName, result);
			if (!found) return null;
			const [ctx, keep] = toolRenderContext(context, "expanded");
			return keep(found.render(options, currentTheme(), ctx));
		},
		retainedCounts: () => ({ factories: ui.factoryCount(), callbacks: bridge.callbackCount(), toolRenderStates: toolRenderState.size }),
		releaseToolRender(keys) {
			for (const key of keys) toolRenderState.delete(key);
		},
		transformMarkdown(markdown, context) {
			let text = markdown;
			for (const ext of runner.extensions) {
				if (!ext.markdownTransformer || !ext.markdownSurfaces.has(context.messageType)) continue;
				try {
					text = ext.markdownTransformer(text, context) ?? text;
				} catch (error) {
					runner.emitError({ extensionPath: ext.path, event: "markdown_transform", error: errorMessage(error) });
				}
			}
			return text;
		},
		theme: () => currentTheme(),
	};
	setTranscriptHost(host, toolRenderState);
	return host;
}

/** Renderer state per row, keyed by tool call ID when there is no row key. */
const toolRenderState = new Map();

function toolRenderContext({ renderKey, ...context }, slot) {
	const key = renderKey || context.toolCallId;
	let entry = toolRenderState.get(key);
	if (!entry) {
		entry = { state: {}, last: {} };
		toolRenderState.set(key, entry);
	}
	const ctx = {
		...context,
		durationMs: optional(context.durationMs),
		state: entry.state,
		lastComponent: entry.last[slot],
		invalidate: () => renderKey && call("ui.invalidateTool", renderKey),
		keyText,
		keyHint,
	};
	const keep = (component) => {
		entry.last[slot] = component ?? undefined;
		return component ?? null;
	};
	return [ctx, keep];
}

async function runOperations(operations, command, cwd, options) {
	const onData = options.dataKey ? (data) => call("bash.data", options.dataKey, typeof data === "string" ? data : String(data)) : () => {};
	const result = await operations.exec(command, cwd, {
		onData,
		signal: signalFor(options.signal),
		timeout: options.timeout,
		env: options.env,
	});
	return { exitCode: result?.exitCode ?? null };
}

function loginCallbacks(keys) {
	const plain = (args) => args.map((arg) => (typeof arg === "function" ? null : arg));
	const forward = (name) => (...args) => callAsync("oauth.callback", keys, name, ...plain(args));
	const notify = (name) => (...args) => void call("oauth.notify", keys, name, ...plain(args));
	return {
		onAuth: notify("onAuth"),
		onDeviceCode: notify("onDeviceCode"),
		onPrompt: (prompt) => forward("onPrompt")(prompt),
		onProgress: notify("onProgress"),
		onManualCodeInput: () => forward("onManualCodeInput")(),
		onSelect: (prompt) => forward("onSelect")(prompt),
		signal: signalFor(keys.signal),
	};
}
