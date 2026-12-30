// Line-based UI of native extensions: widgets, the header, the footer, and `ui.custom` panels render the last
// lines the extension pushed. Size changes and keys go to the extension as notifications.
import { parseKey, truncateToWidth } from "@earendil-works/pi-tui";
import { rpcError } from "./native_rpc.js";

const lineList = (lines) => (Array.isArray(lines) ? lines.map((line) => String(line ?? "")) : []);

/** Terminal rows as a positive integer, else `undefined`. */
const terminalRows = (tui) => {
	try {
		const rows = tui?.terminal?.rows;
		return Number.isInteger(rows) && rows > 0 ? rows : undefined;
	} catch {
		return undefined;
	}
};

export function createSurfaces(state) {
	const surfaces = new Map();

	const component = (id, surface) => {
		const view = {
			render(width) {
				const height = terminalRows(surface.tui);
				if (surface.width !== width || surface.height !== height) {
					surface.width = width;
					surface.height = height;
					state.peer.notify("ui.resize", height === undefined ? { surface: id, width } : { surface: id, width, height });
				}
				const lines = (surface.expanded && surface.expandedLines) || surface.lines;
				return lines.map((line) => truncateToWidth(line, width));
			},
			invalidate() {},
		};
		if (surface.kind === "panel") {
			view.handleInput = (data) => state.peer.notify("ui.key", { surface: id, data, key: parseKey(data) ?? null });
		}
		if (surface.kind === "header") {
			view.setExpanded = (expanded) => {
				surface.expanded = expanded;
			};
			// pi disposes of a header that another extension replaced: this extension lost the slot.
			view.dispose = () => {
				if (surfaces.get(id) !== surface) return;
				surfaces.delete(id);
				state.peer.notify("ui.closed", { surface: id });
			};
		}
		return view;
	};

	const attach = (id, surface, tui) => {
		surface.tui = tui;
		return component(id, surface);
	};

	const push = (surface, lines, expandedLines) => {
		surface.lines = lineList(lines);
		surface.expandedLines = Array.isArray(expandedLines) ? lineList(expandedLines) : undefined;
		surface.tui?.requestRender();
	};

	const ui = () => state.currentCtx().ui;
	const isTui = () => state.currentCtx().mode === "tui";

	const setWidget = ({ key, lines, placement }) => {
		const id = `widget:${key}`;
		const existing = surfaces.get(id);
		if (lines === null || lines === undefined) {
			surfaces.delete(id);
			ui().setWidget(key, undefined);
			return null;
		}
		if (!isTui()) {
			ui().setWidget(key, lineList(lines), { placement });
			return null;
		}
		if (existing && existing.placement === placement) {
			push(existing, lines);
			return null;
		}
		const surface = { kind: "widget", key, placement, lines: lineList(lines) };
		surfaces.set(id, surface);
		ui().setWidget(key, (tui) => attach(id, surface, tui), { placement });
		return null;
	};

	const setFooter = ({ lines }) => {
		const existing = surfaces.get("footer");
		if (lines === null || lines === undefined) {
			surfaces.delete("footer");
			ui().setFooter(undefined);
			return null;
		}
		if (existing) {
			push(existing, lines);
			return null;
		}
		const surface = { kind: "footer", lines: lineList(lines) };
		surfaces.set("footer", surface);
		ui().setFooter((tui) => attach("footer", surface, tui));
		return null;
	};

	const setHeader = ({ lines, expandedLines }) => {
		if (!isTui()) return null;
		const existing = surfaces.get("header");
		if (existing && existing.kind !== "header") throw rpcError(-32602, 'Surface "header" is an open panel');
		if (lines === null || lines === undefined) {
			// Without a header of its own, the extension must not remove the header of another one.
			if (!existing) return null;
			surfaces.delete("header");
			ui().setHeader(undefined);
			return null;
		}
		const surface = existing ?? { kind: "header", expanded: false };
		push(surface, lines, expandedLines);
		if (existing) return null;
		surfaces.set("header", surface);
		ui().setHeader((tui) => attach("header", surface, tui));
		return null;
	};

	const finish = (surface, result) => {
		if (surface.closed) return;
		surface.closed = true;
		if (surface.done) surface.done(result);
		else surface.pendingResult = { result };
	};

	const custom = async ({ surface: id, lines, overlay, overlayOptions }, signal) => {
		const ctx = state.currentCtx();
		if (!ctx.hasUI) throw rpcError(-32001, "pi has no UI in this mode");
		if (typeof id !== "string" || id === "" || surfaces.has(id)) throw rpcError(-32602, `Surface "${id}" is missing or open`);
		const surface = { kind: "panel", lines: lineList(lines) };
		surfaces.set(id, surface);
		const closeFromHost = () => {
			if (surface.closed) return;
			finish(surface, null);
			state.peer.notify("ui.closed", { surface: id });
		};
		signal?.addEventListener("abort", closeFromHost, { once: true });
		try {
			const result = await ctx.ui.custom(
				(tui, _theme, _keybindings, done) => {
					surface.done = done;
					if (surface.pendingResult) queueMicrotask(() => done(surface.pendingResult.result));
					return attach(id, surface, tui);
				},
				{ overlay: Boolean(overlay), overlayOptions },
			);
			return { result: result ?? null };
		} finally {
			signal?.removeEventListener("abort", closeFromHost);
			surfaces.delete(id);
		}
	};

	const methods = {
		"ui.setWidget": setWidget,
		"ui.setFooter": setFooter,
		"ui.setHeader": setHeader,
		"ui.custom": custom,
		"ui.update": ({ surface, lines, expandedLines }) => {
			const target = surfaces.get(surface);
			if (!target) throw rpcError(-32602, `No surface "${surface}"`);
			push(target, lines, expandedLines);
			return null;
		},
		"ui.close": ({ surface, result }) => {
			const target = surfaces.get(surface);
			if (target?.kind === "panel") finish(target, result ?? null);
			else if (target?.kind === "widget") setWidget({ key: target.key, lines: null });
			else if (target?.kind === "footer") setFooter({ lines: null });
			else if (target?.kind === "header") setHeader({ lines: null });
			return null;
		},
	};

	/** The extension stopped: close panels and remove its widgets, header, and footer. */
	const closeAll = () => {
		for (const [id, surface] of [...surfaces]) {
			try {
				if (surface.kind === "panel") finish(surface, null);
				else if (surface.kind === "widget") ui().setWidget(surface.key, undefined);
				else if (surface.kind === "header") ui().setHeader(undefined);
				else ui().setFooter(undefined);
			} catch {
				// The session may be gone already.
			}
			surfaces.delete(id);
		}
	};

	return { methods, closeAll };
}
