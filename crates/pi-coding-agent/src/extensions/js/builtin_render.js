import { call } from "./bridge.js";

const known = new Set();
const builtins = new WeakSet();
export const isBuiltinRenderer = renderer => builtins.has(renderer);

// An unwrapped next() stays on the Rust side. A decorator may draw its component at any width.
export function builtinRenderer(name) {
	if (!known.has(name)) {
		if (!call("ui.builtinRenderer", name)) return undefined;
		known.add(name);
	}
	const component = (result, { state, lastComponent, invalidate, ...context }) => ({
		render: (width) => call("ui.builtinRenderer", name, context, result, width),
		invalidate() {},
	});
	const renderer = {
		renderCall: (args, theme, context) => component(null, { ...context, args }),
		renderResult: (result, options, theme, context) => component(result, { ...context, ...options }),
	};
	builtins.add(renderer);
	return renderer;
}
