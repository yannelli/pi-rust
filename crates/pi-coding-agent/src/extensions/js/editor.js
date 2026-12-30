// Upstream's `Editor` with the completion list of the Rust editor: it also works with providers that answer slowly, and it
// follows every edit and cursor move.
import { Editor, getKeybindings } from "../pi-tui/src/index.ts";

/** How long an aborted completion request can hold up the next one. */
const ABORT_GRACE_MS = 250;

const {
	applyAutocompleteSuggestions,
	cancelAutocompleteRequest,
	createAutocompleteList,
	handleInput,
	insertCharacter,
	requestAutocomplete,
	runAutocompleteRequest,
} = Editor.prototype;

const textBeforeCursor = (editor) => editor.state.lines[editor.state.cursorLine]?.slice(0, editor.state.cursorCol) ?? "";

/** An argument of a slash command starts at the cursor: "/model " or "/mcp login ". */
const isAtSlashArgumentStart = (editor) => {
	const before = textBeforeCursor(editor);
	return editor.isInSlashCommandContext(before) && /\s$/.test(before);
};

/** Lists the arguments that can follow a completed command name or argument. */
const requestNextArguments = (editor) => {
	if (isAtSlashArgumentStart(editor)) editor.tryTriggerAutocomplete();
};

/** An argument typed in full leaves nothing to complete, so Enter runs the command. */
const isTypedInFull = (editor) =>
	editor.autocompleteList.getSelectedItem()?.value.trimEnd() === editor.autocompletePrefix &&
	editor.isInSlashCommandContext(textBeforeCursor(editor));

/** Without a chosen row, Tab takes the first one, and Up and the page keys start from it. */
const chooseFirstRow = (list, data) => {
	const keys = ["tui.input.tab", "tui.select.up", "tui.select.pageUp", "tui.select.pageDown"];
	if (list.selectedIndex < 0 && keys.some((key) => getKeybindings().matches(data, key))) list.setSelectedIndex(0);
};

const corrected = {
	/** Upstream asks again only after typed letters, Backspace, Delete, and the arrow keys. */
	handleInput(data) {
		const list = this.autocompleteState ? this.autocompleteList : undefined;
		if (list) {
			chooseFirstRow(list, data);
			if (isTypedInFull(this) && getKeybindings().matches(data, "tui.select.confirm")) this.cancelAutocomplete();
		}
		const { cursorLine, cursorCol } = this.state;
		const [text, token] = [this.getText(), this.autocompleteStartToken];
		handleInput.call(this, data);
		const edited = this.getText() !== text;
		if (this.autocompleteStartToken !== token) {
			const completed = list && edited && !this.autocompleteState && !this.autocompletePending;
			if (completed && getKeybindings().matches(data, "tui.input.tab")) requestNextArguments(this);
			return;
		}
		if (!edited && this.state.cursorLine === cursorLine && this.state.cursorCol === cursorCol) return;
		if (this.autocompleteState === "force" && textBeforeCursor(this) === "") this.cancelAutocomplete();
		else if (this.autocompleteState) this.updateAutocomplete();
		else if (edited) this.requestAutocompleteInContext();
	},

	requestAutocompleteInContext() {
		const before = textBeforeCursor(this);
		if (this.isInSlashCommandContext(before) || this.autocompleteTriggerPattern.test(before)) {
			this.tryTriggerAutocomplete();
		}
	},

	createAutocompleteList(...args) {
		const list = createAutocompleteList.apply(this, args);
		const { onSelect } = list;
		list.onSelect = (item) => {
			onSelect(item);
			requestNextArguments(this);
		};
		return list;
	},

	/** No row starts out chosen for an argument the user has not begun, so Enter still runs the command as typed. */
	applyAutocompleteSuggestions(suggestions, state) {
		applyAutocompleteSuggestions.call(this, suggestions, state);
		if (state === "regular" && isAtSlashArgumentStart(this)) this.autocompleteList.selectedIndex = -1;
	},

	/** `autocompletePending` holds the options of the request without an answer yet: debounced, queued, or running. */
	requestAutocomplete(options) {
		const token = this.autocompleteStartToken;
		requestAutocomplete.call(this, options);
		if (this.autocompleteStartToken !== token) this.autocompletePending = options;
	},

	/** Upstream makes the next request wait for this one, so one that fails or never ends stopped completions for good. */
	cancelAutocompleteRequest() {
		const running = this.autocompleteAbort && this.autocompleteRequestTask;
		cancelAutocompleteRequest.call(this);
		this.autocompletePending = undefined;
		this.autocompleteUnmatched = false;
		if (!running) return;
		const grace = new Promise((resolve) => setTimeout(resolve, ABORT_GRACE_MS));
		this.autocompleteRequestTask = Promise.race([running.catch(() => {}), grace]);
	},

	/** `autocompleteUnmatched` tells that the last answer had no suggestions for the text. */
	async runAutocompleteRequest(requestId, controller, text, line, col, options) {
		try {
			await runAutocompleteRequest.call(this, requestId, controller, text, line, col, options);
		} finally {
			if (!controller.signal.aborted) this.autocompletePending = undefined;
		}
		if (controller.signal.aborted || this.autocompleteState) return;
		if (this.getText() === text) this.autocompleteUnmatched = !options.force;
		else if (options.force && options.explicitTab) requestNextArguments(this);
	},

	/** Upstream asks again after any key only while the list is open, so the space of a `/model ` typed before the first
	 * answer left no list. A list that is loading counts as open. */
	insertCharacter(...args) {
		const loading = !this.autocompleteState && this.autocompletePending && !this.autocompletePending.force;
		const token = this.autocompleteStartToken;
		insertCharacter.apply(this, args);
		if (loading && this.autocompleteStartToken === token) this.tryTriggerAutocomplete();
	},
};
for (const [name, value] of Object.entries(corrected)) {
	Object.defineProperty(Editor.prototype, name, { value, writable: true, configurable: true });
}
