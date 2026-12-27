// Upstream's `Editor`, corrected for completion providers that answer slowly, as the Rust editor is.
import { Editor } from "../pi-tui/src/index.ts";

/** How long an aborted completion request can hold up the next one. */
const ABORT_GRACE_MS = 250;

const { cancelAutocompleteRequest, insertCharacter, requestAutocomplete, runAutocompleteRequest } = Editor.prototype;

const corrected = {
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
		if (!running) return;
		const grace = new Promise((resolve) => setTimeout(resolve, ABORT_GRACE_MS));
		this.autocompleteRequestTask = Promise.race([running.catch(() => {}), grace]);
	},

	async runAutocompleteRequest(requestId, controller, ...rest) {
		try {
			await runAutocompleteRequest.call(this, requestId, controller, ...rest);
		} finally {
			if (!controller.signal.aborted) this.autocompletePending = undefined;
		}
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
