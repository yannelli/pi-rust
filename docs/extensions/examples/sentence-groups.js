// Copy to .pi/extensions/sentence-groups.js.
export default function (pi) {
	if (typeof pi.registerTranscriptView !== "function") return;
	const separate = new Set(["edit", "write", "apply_patch"]);
	const edits = row => row.toolName === "bash" && /\bsed -i\b|\btee\b|>/.test(row.argsPreview?.command ?? "");
	const words = { read: ["Read", "file"], grep: ["Searched", "pattern"], bash: ["Ran", "command"] };
	function sentence(tools) {
		const counts = new Map();
		for (const { toolName } of tools) counts.set(toolName, (counts.get(toolName) ?? 0) + 1);
		return [...counts].map(([name, count]) => {
			const [verb, noun] = Object.hasOwn(words, name) ? words[name] : ["Used", name];
			return `${verb} ${count} ${noun}${count > 1 ? "s" : ""}`;
		}).join(", ");
	}

	pi.registerTranscriptView({
		plan({ turns }, { ui }) {
			const plans = {};
			for (const turn of turns) {
				const blocks = [];
				let run = [];
				function finish() {
					const tools = run.filter(row => row.kind === "tool");
					if (tools.length >= 2) blocks.push({
						id: "run:" + tools[0].toolCallId, from: run[0].id, to: run.at(-1).id,
						lines: [ui.theme.fg("muted", sentence(tools))], indent: "  ⎿ ",
					});
					run = [];
				}
				for (const row of turn.rows) {
					const tool = row.kind === "tool" && !separate.has(row.toolName) && !edits(row);
					const quiet = row.kind === "assistant" && !row.text && !row.thinking;
					if (tool || (quiet && run.length)) run.push(row);
					else finish();
				}
				finish();
				plans[turn.id] = blocks;
			}
			return plans;
		},
	});
}
