// `ctx.ui` (upstream `ExtensionUIContext`). Dialogs and plain calls go to the Rust `ExtensionUi`
// of the session `target`; component factories stay here and Rust creates their components by id
// when the TUI shows them (`createComponent`).
import { Editor, KeybindingsManager, setKeybindings, truncateToWidth, TUI_KEYBINDINGS, TuiAltScreen, TuiMainScreen } from "@earendil-works/pi-tui";
import { call, callAsync, invokeCallback, optional, registerCallback, releaseCallback, signalFor, signalId } from "./bridge.js";
import { currentTheme, getEditorTheme, themeByName } from "./theme.js";
import { transcriptFor } from "./transcript.js";

/** Key of the hidden third `notify` argument: the extension path for `notification` events. */
export const NOTIFY_SOURCE = Symbol("notifySource");

const factories = new Map();
export const factoryCount = () => factories.size;
let nextFactory = 1;

/** Keep a component factory; Rust refers to it by the returned id. */
export function registerFactory(kind, factory) {
	const id = nextFactory++;
	factories.set(id, { kind, factory });
	return id;
}

export function releaseFactory(id) {
	const entry = factories.get(id);
	entry?.slots?.delete(entry.slot);
	factories.delete(id);
}

const tuiHandles = new Map();

/** The same TUI reference follows the session through regular/fullscreen switches. */
function tuiHandle(target) {
	if (tuiHandles.has(target)) return tuiHandles.get(target);
	const terminal = {
		get columns() {
			return call("ui.terminalSize", target)[0];
		},
		get rows() {
			return call("ui.terminalSize", target)[1];
		},
		get width() {
			return this.columns;
		},
		get height() {
			return this.rows;
		},
		write(data) {
			call("ui.writeTerminal", target, String(data), null);
		},
	};
	const handle = {
		terminal,
		flash(message, durationMs) {
			call("ui.flash", target, message, durationMs ?? null);
		},
		get children() {
			return transcriptFor(target).children;
		},
		getShowHardwareCursor: () => call("ui.getShowHardwareCursor", target),
		setShowHardwareCursor(enabled) {
			call("ui.setShowHardwareCursor", target, Boolean(enabled));
		},
		invalidate() {
			call("ui.invalidate", target);
		},
		requestRender: (force) => call("ui.requestRender", target, Boolean(force)),
		stop: () => call("ui.stop", target),
		start: () => call("ui.start", target),
		get columns() {
			return terminal.columns;
		},
		get rows() {
			return terminal.rows;
		},
		get mode() {
			return call("ui.tuiMode", target);
		},
	};
	const proxy = new Proxy(handle, {
		getPrototypeOf: () => (handle.mode === "fullscreen" ? TuiAltScreen : TuiMainScreen).prototype,
	});
	tuiHandles.set(target, proxy);
	return proxy;
}

let keybindings;

/** The app keybindings (`keybindings.json` over the defaults), also as pi-tui's global ones. */
export function appKeybindings() {
	if (!keybindings) {
		const { definitions, user } = call("ui.keybindings");
		keybindings = new KeybindingsManager({ ...TUI_KEYBINDINGS, ...definitions }, user);
		setKeybindings(keybindings);
	}
	return keybindings;
}

/** Called by Rust: build the component of factory `id`. `doneKey` resolves a `custom()` call. */
export async function createComponent(id, target, extra) {
	const entry = factories.get(id);
	if (!entry) return null;
	if (entry.slots) releaseFactory(id);
	const tui = tuiHandle(target);
	const theme = currentTheme();
	switch (entry.kind) {
		case "custom": {
			const done = (result) => call("ui.customDone", id, result === undefined ? null : result);
			return await entry.factory(tui, theme, appKeybindings(), done);
		}
		case "footer":
			return await entry.factory(tui, theme, footerData(target));
		case "editor":
			return attachEditor(await entry.factory(tui, getEditorTheme(), appKeybindings()), target);
		case "autocomplete":
			return entry.factory(extra);
		default:
			return await entry.factory(tui, theme);
	}
}

/** Wire a custom editor to the app like upstream `setCustomEditorComponent`: its submit, change,
 * escape, Ctrl+D, paste, and app actions reach the Rust TUI. */
async function attachEditor(editor, target) {
	if (!editor) return editor;
	await transcriptFor(target).mount(editor);
	const send = (kind, value) => call("ui.editorEvent", target, kind, value ?? null);
	editor.onSubmit = (text) => send("submit", text);
	editor.onChange = (text) => send("change", editor.getExpandedText?.() ?? text);
	editor.setAutocompleteProvider?.(baseAutocomplete(target));
	if (editor.embedWorkingStatus === true && typeof editor.setWorkingStatusIndicator === "function") {
		editor.__piWorkingStatus = (frame) => {
			editor.setWorkingStatusIndicator(frame ? {
				renderInBorder: (width) => truncateToWidth(frame.line, width, ""),
				renderSpinnerInBorder: (width) => truncateToWidth(frame.spinner, width, ""),
			} : undefined);
		};
	}
	if (editor.actionHandlers instanceof Map) {
		editor.onEscape ??= () => send("escape");
		editor.onCtrlD ??= () => send("ctrlD");
		editor.onPasteImage ??= () => send("pasteImage");
		editor.onExtensionShortcut ??= (data) => call("ui.editorShortcut", target, data) === true;
		for (const action of call("ui.editorActions", target) ?? []) {
			editor.actionHandlers.set(action, () => send("action", action));
		}
	}
	return editor;
}

// Only the bundled Editor shares the native editor's snapshot format. Other
// components receive plain text with the paste markers already expanded.
export function getEditorDraft(editor) {
	if (!(editor instanceof Editor)) return null;
	const frame = ({ state, pastes, pasteCounter }) => ({ ...state, pastes: [...pastes], pasteCounter });
	return { current: frame(editor), undo: editor.undoStack.stack.map(frame) };
}

export function setEditorDraft(editor, text, draft) {
	if (!draft || !(editor instanceof Editor)) {
		editor.setText(text);
		return;
	}
	const { current, undo } = draft;
	const raw = current.lines.join("\n");
	editor.setText(raw);
	if (editor.getText() !== raw) return;
	editor.pastes = new Map(current.pastes);
	editor.pasteCounter = current.pasteCounter;
	editor.state.cursorLine = current.cursorLine;
	editor.setCursorCol(current.cursorCol);
	editor.undoStack.clear();
	for (const { pastes, pasteCounter, ...state } of undo) {
		editor.undoStack.push({ state, pastes: new Map(pastes), pasteCounter });
	}
}

function footerData(target) {
	return {
		getGitBranch: () => optional(call("ui.footer", target, "gitBranch")),
		getExtensionStatuses: () => new Map(Object.entries(call("ui.footer", target, "statuses") ?? {})),
		getAvailableProviderCount: () => call("ui.footer", target, "providerCount") ?? 0,
		onBranchChange: (callback) => {
			const key = registerCallback(() => callback());
			call("ui.onBranchChange", target, key);
			return () => {
				call("ui.offBranchChange", target, key);
				releaseCallback(key);
			};
		},
		getSessionStats: () => optional(call("ui.footer", target, "sessionStats")),
		getRunState: () => call("ui.footer", target, "runState") ?? "idle",
	};
}

function dialogOptions(opts) {
	if (!opts) return {};
	const options = { timeout: opts.timeout, signal: signalId(opts.signal) };
	if (typeof opts.prefill === "string") options.prefill = opts.prefill;
	if (opts.secret) options.secret = true;
	if (opts.blockedKind) options.blockedKind = opts.blockedKind;
	return options;
}

const terminalInputHandlers = new Map();

/** Called by Rust for each terminal input chunk; returns the first handler's verdict. */
export function terminalInput(data) {
	let current = data;
	for (const handler of [...terminalInputHandlers.values()]) {
		const result = handler(current);
		if (result?.consume) return { consume: true };
		if (typeof result?.data === "string") current = result.data;
	}
	return current === data ? undefined : { data: current };
}

export function createUiContext(target, prompt) {
	const slots = new Map();
	const replace = (kind, factory, slot = kind) => {
		releaseFactory(slots.get(slot));
		if (typeof factory !== "function") return null;
		const id = registerFactory(kind, factory);
		Object.assign(factories.get(id), { slots, slot });
		slots.set(slot, id);
		return id;
	};
	const factoryCall = (op, kind, factory, ...rest) => call(op, target, replace(kind, factory), ...rest);
	return {
		select: (title, options, opts) =>
			prompt("select", title, () => callAsync("ui.select", target, title, options, dialogOptions(opts))).then(optional),
		confirm: (title, message, opts) =>
			prompt("confirm", title, () => callAsync("ui.confirm", target, title, message, dialogOptions(opts))),
		input: (title, placeholder, opts) =>
			prompt("input", title, () =>
				callAsync("ui.input", target, title, placeholder ?? null, dialogOptions(opts)).then(optional),
			),
		editor: (title, prefill) =>
			prompt("editor", title, () => callAsync("ui.editor", target, title, prefill ?? null).then(optional)),
		custom: (factory, options) =>
			prompt("custom", undefined, async () => {
				const id = registerFactory("custom", factory);
				let handleKey, visibleKey;
				try {
					const onHandle = options?.onHandle;
					handleKey = onHandle ? registerCallback((overlay) => onHandle(overlayHandle(target, overlay))) : undefined;
					const overlay = typeof options?.overlayOptions === "function" ? options.overlayOptions() : options?.overlayOptions;
					if (typeof overlay?.visible === "function") visibleKey = registerCallback(overlay.visible);
					const result = await callAsync("ui.custom", target, id, {
						overlay: Boolean(options?.overlay),
						overlayOptions: overlay && { ...overlay, visible: undefined, visibleKey },
						handleKey,
						blocked: options?.blocked ?? null,
						signal: signalId(options?.signal),
					});
					return optional(result);
				} finally {
					if (handleKey !== undefined) releaseCallback(handleKey);
					if (visibleKey !== undefined) releaseCallback(visibleKey);
					releaseFactory(id);
				}
			}),
		notify: (message, type, source) =>
			call("ui.notify", target, String(message), type ?? null, source?.[NOTIFY_SOURCE] ?? null),
		onTerminalInput: (handler) => {
			const key = registerCallback(handler);
			terminalInputHandlers.set(key, handler);
			call("ui.terminalInput", target, true);
			return () => {
				terminalInputHandlers.delete(key);
				releaseCallback(key);
				if (terminalInputHandlers.size === 0) call("ui.terminalInput", target, false);
			};
		},
		setStatus: (key, text) => call("ui.setStatus", target, key, text ?? null),
		setWorkingMessage: (message) => call("ui.setWorkingMessage", target, message ?? null),
		setWorkingVisible: (visible) => call("ui.setWorkingVisible", target, Boolean(visible)),
		setWorkingIndicator: (options) => call("ui.setWorkingIndicator", target, options ?? null),
		setHiddenThinkingLabel(label) {
			transcriptFor(target).resetThinkingLabels();
			call("ui.setHiddenThinkingLabel", target, label ?? null);
		},
		setChatStyle: (options) => call("ui.setChatStyle", target, options ?? null),
		setWidget: (key, content, options) => {
			const placement = options?.placement ?? null;
			const id = replace("widget", content, `widget:${key}`);
			if (id !== null) {
				return call("ui.setWidgetComponent", target, key, id, placement);
			}
			return call("ui.setWidget", target, key, content ?? null, placement);
		},
		setFooter: (factory) => factoryCall("ui.setFooter", "footer", factory),
		setHeader: (factory) => factoryCall("ui.setHeader", "header", factory),
		setSidePanel: (factory, options) =>
			factoryCall("ui.setSidePanel", "sidePanel", factory, options ?? null),
		setBottomBar: (factory) => factoryCall("ui.setBottomBar", "bottomBar", factory),
		setTitle: (title) => call("ui.setTitle", target, String(title)),
		writeTerminal: (data, options) => call("ui.writeTerminal", target, String(data), options ?? null),
		pasteToEditor: (text) => call("ui.pasteToEditor", target, String(text)),
		setEditorText: (text) => call("ui.setEditorText", target, String(text)),
		getEditorText: () => call("ui.getEditorText", target) ?? "",
		addAutocompleteProvider: (factory) => call("ui.addAutocompleteProvider", target, registerFactory("autocomplete", factory)),
		setEditorComponent: (factory) => {
			editorFactory = factory;
			if (factory === undefined) transcriptFor(target).unmount();
			return factoryCall("ui.setEditorComponent", "editor", factory);
		},
		getEditorComponent: () => editorFactory,
		get theme() {
			return currentTheme();
		},
		getAllThemes: () => call("ui.getAllThemes", target).map((info) => ({ name: info.name, path: optional(info.path) })),
		getTheme: (name) => themeByName(name),
		setTheme: (theme) => {
			const name = typeof theme === "string" ? theme : theme?.name;
			if (!name) return { success: false, error: "Theme has no name" };
			const error = optional(call("ui.setTheme", target, name));
			return error === undefined ? { success: true } : { success: false, error };
		},
		setTranscriptBlock: (id, open) => call("ui.setTranscriptBlock", target, id, open),
		refreshTranscript: turns => call("ui.refreshTranscript", target, turns ?? null),
		getToolsExpanded: () => Boolean(call("ui.getToolsExpanded", target)),
		setToolsExpanded: (expanded) => call("ui.setToolsExpanded", target, Boolean(expanded)),
	};
}

let editorFactory;

/** The `OverlayHandle` of a `custom()` overlay; calls go to the Rust TUI. */
function overlayHandle(target, id) {
	const op = (method, arg) => call("ui.overlay", target, id, method, arg ?? null);
	return {
		hide: () => op("hide"),
		setHidden: (hidden) => op("setHidden", Boolean(hidden)),
		isHidden: () => Boolean(op("isHidden")),
		focus: () => op("focus"),
		unfocus: () => op("unfocus"),
		isFocused: () => Boolean(op("isFocused")),
		getBounds: () => optional(op("getBounds")),
	};
}

/** The built-in provider as the `current` of the first `addAutocompleteProvider` factory. */
function baseAutocomplete(target) {
	return {
		getSuggestions: async (lines, cursorLine, cursorCol, options) => {
			const args = [lines, cursorLine, cursorCol, Boolean(options?.force), signalId(options?.signal) ?? null];
			return optional(await callAsync("ui.autocompleteBase", target, ...args)) ?? null;
		},
		applyCompletion: (lines, cursorLine, cursorCol, item, prefix) =>
			call("ui.autocompleteApply", lines, cursorLine, cursorCol, item, prefix),
		shouldTriggerFileCompletion: (lines, cursorLine, cursorCol) =>
			call("ui.autocompleteFileTrigger", lines, cursorLine, cursorCol),
	};
}

/** Called by Rust: apply the `addAutocompleteProvider` factories `ids` in order to the built-in
 * provider; the result keeps the trigger characters of every provider in the chain. */
export function autocompleteChain(target, ids) {
	let provider = baseAutocomplete(target);
	const triggers = new Set();
	for (const id of ids) {
		const entry = factories.get(id);
		if (!entry) continue;
		provider = entry.factory(provider) ?? provider;
		for (const trigger of provider.triggerCharacters ?? []) triggers.add(trigger);
	}
	const triggerCharacters = [...triggers];
	if (triggerCharacters.length > 0) provider.triggerCharacters = triggerCharacters;
	return { provider, triggerCharacters };
}

/** Called by Rust: give a custom editor the chain, as upstream `setupAutocompleteProvider` does. Upstream's editor closes
 * its list then, and nothing asks again before the next key, so a list that is open or loading is asked of the chain. */
export function setEditorAutocomplete(editor, chain) {
	const pending = editor.autocompletePending;
	const open = editor.autocompleteState && { force: editor.autocompleteState === "force", explicitTab: false };
	const selected = editor.autocompleteList?.getSelectedItem?.()?.value;
	editor.setAutocompleteProvider?.(chain.provider);
	const request = pending ?? open;
	if (!request || typeof editor.requestAutocomplete !== "function") return;
	editor.requestAutocomplete(request);
	if (selected === undefined) return;
	// Keep the row the user moved to.
	void editor.autocompleteRequestTask?.then(() => {
		const index = editor.autocompleteList?.filteredItems?.findIndex((item) => item.value === selected) ?? -1;
		if (index > 0) editor.autocompleteList.setSelectedIndex(index);
	});
}

/** Called by Rust with a chain from `autocompleteChain`; `signal` is the id of the signal of a `getSuggestions` call. */
export async function autocomplete(chain, method, args, signal) {
	const provider = chain.provider;
	if (method === "getSuggestions") args[3].signal = signalFor(signal);
	if (typeof provider[method] !== "function") return null;
	return (await provider[method](...args)) ?? null;
}

export { invokeCallback };
