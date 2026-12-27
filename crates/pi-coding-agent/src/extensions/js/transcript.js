// The live upstream message objects for extensions that decorate the transcript.
// Native rows keep their Rust renderer and receive mouse events at their new positions.
import { Container, Markdown } from "@earendil-works/pi-tui";
import { hasUserPatch } from "./component_patches.js";
import { getMarkdownTheme } from "./theme.js";

const views = new Map();
const originalMarkdown = Markdown.prototype.render;
let UserMessageComponent;
let AssistantMessageComponent;
let host;
let toolStates;

export function setTranscriptHost(current, states) {
	host = current;
	toolStates = states;
}

export function transcriptFor(target) {
	if (!views.has(target)) views.set(target, new Transcript());
	return views.get(target);
}

const transformers = [(markdown, context) => host.transformMarkdown(markdown, context)];

function assistantMessage(data) {
	if (data.displayText == null || !data.message) return data.message;
	let replacement = data.displayText;
	const content = data.message.content.flatMap((part) => {
		if (part.type !== "text") return [part];
		const text = replacement;
		replacement = undefined;
		return text ? [{ ...part, text }] : [];
	});
	return { ...data.message, content };
}

class NativeRow {
	constructor(index) {
		this.index = index;
	}
	render() {
		return this.lines;
	}
	invalidate() {}
	handleMouse(event) {
		return { handled: true, native: this.index, y: event.y, height: event.height };
	}
}

class ToolRow extends NativeRow {
	updateDisplay() {
		this.toolDefinition = host.toolRenderers(this.toolName);
		this.rendererState = toolStates.get(this.toolCallId)?.state;
	}
	setExpanded(expanded) {
		this.expanded = expanded;
	}
}

function updateRow(index, previous, data) {
	const { pad, messageId, timestamp } = data;
	switch (data.kind) {
		case "user":
			return previous ?? new UserMessageComponent(data.text, getMarkdownTheme(), pad, transformers, messageId, timestamp);
		case "assistant": {
			const row = previous ?? new AssistantMessageComponent(undefined, data.hide, getMarkdownTheme(), data.label,
				pad, transformers, messageId, timestamp);
			if (row.outputPad !== pad) row.setOutputPad(pad);
			if (row.hideThinkingBlock !== data.hide) row.setHideThinkingBlock(data.hide);
			if (row.sourceLabel !== data.label) {
				row.sourceLabel = data.label;
				row.setHiddenThinkingLabel(data.label);
			}
			if (data.message) row.updateContent(assistantMessage(data), data.streaming);
			return row;
		}
		case "tool": {
			const row = Object.assign(previous ?? new ToolRow(index), data);
			row.updateDisplay();
			return row;
		}
		default:
			return Object.assign(previous ?? new NativeRow(index), data);
	}
}

class Transcript {
	chat = new Container();
	editors = new Container();
	document = new Container();
	observed = false;

	constructor() {
		this.document.addChild(new Container());
		this.document.addChild(new Container());
		this.document.addChild(this.chat);
		this.roots = [this.document, this.editors];
	}

	get children() {
		this.observed = true;
		return this.roots;
	}

	resetThinkingLabels() {
		for (const row of this.chat.children) {
			if (AssistantMessageComponent && row instanceof AssistantMessageComponent) row.sourceLabel = undefined;
		}
	}

	unmount() {
		this.editors.clear();
		this.chat.clear();
		this.observed = false;
	}

	async mount(editor) {
		this.editors.clear();
		this.editors.addChild(editor);
		if (this.observed || Markdown.prototype.render !== originalMarkdown || hasUserPatch()) {
			// Ordinary sessions must not import the upstream message components.
			({ UserMessageComponent } = await import("../pi-coding-agent/src/modes/interactive/components/user-message.ts"));
			({ AssistantMessageComponent } = await import("../pi-coding-agent/src/modes/interactive/components/assistant-message.ts"));
			editor.__piTranscript = () => this;
		}
	}

	render(width, length, changes) {
		const rows = this.chat.children;
		rows.length = length;
		for (const [index, same, data] of changes) rows[index] = updateRow(index, same ? rows[index] : undefined, data);
		return this.chat.render(width);
	}

	handleMouse(event) {
		const result = this.chat.handleMouse(event);
		if (!result) return;
		// Dispatch targets contain live components and cannot cross the JSON bridge.
		const { handled, render, capture, focus, native, y, height } = result;
		return { handled, render, capture, focus, native, y, height };
	}

	invalidate() {
		this.chat.invalidate();
	}
}
