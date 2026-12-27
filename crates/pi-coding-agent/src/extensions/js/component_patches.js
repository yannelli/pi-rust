// Capture these before the first extension importing pi-coding-agent runs. Don't load the
// upstream components in sessions that never import them.
import { call } from "./bridge.js";

let components;
export function trackComponents(User, Assistant, Model, Settings) {
	components = {
		User, Assistant,
		user: User.prototype.render,
		assistant: Assistant.prototype.render,
		update: Assistant.prototype.updateContent,
		model: { type: Model, render: Model.prototype.render },
		settings: { type: Settings, render: Settings.prototype.render },
	};
}

export function hasUserPatch() {
	return !!components && components.User.prototype.render !== components.user;
}

let active = false;
export function syncMessagePatches() {
	if (!components) return;
	const { Assistant } = components;
	const user = hasUserPatch();
	const assistant = Assistant.prototype.render !== components.assistant || Assistant.prototype.updateContent !== components.update;
	// The same wrapper can now refer to different settings. Refresh existing rows as well.
	if (user || assistant || active) call("ui.messagePatches", user, assistant);
	active = user || assistant;
}

export function hasSelectorPatch(kind) {
	const selector = components?.[kind];
	return !!selector && selector.type.prototype.render !== selector.render;
}

export function renderPatchedComponent(input, width, transform) {
	if (input.selector) {
		// Rust retains focus, input and layout. The original Container.render reads its children.
		const selector = Object.create(components[input.selector].type.prototype);
		selector.children = [{ render: () => input.lines }];
		return selector.render(width);
	}
	const { User, Assistant } = components;
	const args = [input.pad, [transform], input.id ?? undefined, input.timestamp ?? undefined];
	if (input.text !== undefined) return new User(input.text, undefined, ...args).render(width);
	const component = new Assistant(undefined, false, undefined, input.label, ...args);
	component.updateContent(input.message, input.streaming);
	return component.render(width);
}
