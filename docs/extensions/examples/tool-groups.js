// Copy to .pi/extensions/tool-groups.js. Ctrl+Shift+G toggles the newest group.
export default function (pi) {
	if (typeof pi.registerTranscriptView !== "function") return;
	const separate = new Set(["edit", "write"]);
	const member = row => row.kind === "tool"
		? !separate.has(row.toolName)
		: row.kind === "assistant" && !row.text && row.toolCalls && row.stopReason !== "length";

	function group(turn, theme) {
		const blocks = [];
		let run = [];
		function finish() {
			const tools = run.filter(row => row.kind === "tool");
			if (tools.length >= 2) {
				const counts = new Map();
				for (const { toolName } of tools) counts.set(toolName, (counts.get(toolName) ?? 0) + 1);
				const parts = [...counts].map(([name, count]) => `${name}×${count}`);
				const errors = tools.filter(tool => tool.status === "error").length;
				const busy = tools.find(tool => tool.status === "running");
				if (errors) parts.push(`${errors} failed`);
				if (busy) parts.push(busy.toolName + "…");
				const label = `${tools.length} calls · ${parts.join(" · ")}`;
				blocks.push({
					id: "group:" + tools[0].toolCallId, from: run[0].id, to: run.at(-1).id,
					lines: [theme.fg("muted", "▸ " + label)], openLines: [theme.fg("muted", "▾ " + label)],
					indent: theme.fg("dim", "│ "),
				});
			}
			run = [];
		}
		for (const row of turn.rows) member(row) ? run.push(row) : finish();
		finish();
		if (turn.state === "running" && blocks.length && blocks.at(-1).to === turn.rows.at(-1).id) {
			blocks.at(-1).grow = ["tool", "assistant"];
		}
		return blocks;
	}

	function fold(turn, blocks) {
		const rows = turn.rows;
		const first = rows.findIndex(row => row.kind === "assistant");
		const answer = rows.findLastIndex(row => row.kind === "assistant" && row.text);
		if (turn.state !== "settled" || first < 0 || answer <= first) return blocks;
		const steps = rows.slice(first, answer);
		const tools = steps.filter(row => row.kind === "tool");
		if (!tools.length) return blocks;
		const seconds = (tools.reduce((sum, tool) => sum + (tool.durationMs ?? 0), 0) / 1000).toFixed(1);
		const label = `${steps.filter(r => r.kind === "assistant").length} steps · ${tools.length} tools · ${seconds}s`;
		return [{
			id: "turn:" + rows[first].timestamp, from: rows[first].id, to: rows[answer - 1].id,
			lines: ["▸ " + label], openLines: ["▾ " + label],
		}, ...blocks];
	}

	pi.registerTranscriptView({
		plan({ turns }, { ui }) {
			const plans = {};
			for (const turn of turns) plans[turn.id] = fold(turn, group(turn, ui.theme));
			return plans;
		},
	});
	pi.registerShortcut("ctrl+shift+g", { handler: ({ ui }) => ui.setTranscriptBlock("last", "toggle") });
}
