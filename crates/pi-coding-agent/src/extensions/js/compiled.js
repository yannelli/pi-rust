// Keep registration order, conflicts, context and UI ownership with pi's existing runner.
// Only pass fields the native handler uses. Never import or evaluate the original module.
import { call } from "./bridge.js";

function settings(pi) {
	pi.registerFlag("compile", { type: "string", description: "Native compilation: on or off" });
	pi.registerFlag("compile-bypass", { type: "string", description: "Skip compilation for comma-separated filenames or paths" });
	pi.registerCommand("compile", {
		description: "Manage native compilation",
		async handler(_, ctx) {
			while (true) {
				const { title, choices } = call("compile.menu");
				const selected = await ctx.ui.select(title, choices);
				if (selected === undefined) return;
				const index = choices.indexOf(selected);
				if (index < 0) return;
				call("compile.toggle", index);
				ctx.ui.notify("Saved. Run /reload to apply.", "info");
			}
		},
	});
}

export function factory(spec) {
	if (spec.settings) return settings;
	return (pi) => {
		spec.handlers.forEach(({ kind, inputs, ...definition }, index) => {
			const run = (data, ctx) => {
				const values = inputs.map(key => kind === "command" ? data : data[key]);
				const output = call("compile.run", spec.id, index, values);
				if (!output) return;
				for (const [method, ...args] of output.ui) ctx.ui[method](...args);
				return output.result;
			};
			if (kind === "event") pi.on(definition.name, run);
			if (kind === "command") pi.registerCommand(definition.name, {
				description: definition.description ?? undefined, handler: run,
			});
			if (kind === "tool") pi.registerTool({
				...definition, execute: (_id, params, _signal, _update, ctx) => run(params, ctx),
			});
		});
	};
}
