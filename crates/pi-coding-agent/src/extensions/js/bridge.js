// Calls into the Rust extension host. `call` ops run synchronously on this thread; `callAsync`
// ops run on tokio and return promises. Values cross as JSON, so functions stay on this side.
import piHost from "pi:host";

export function call(op, ...args) {
	return piHost.call("ext.sync", op, ...args);
}

export function callAsync(op, ...args) {
	return piHost.call("ext.async", op, ...args);
}

/**
 * pi-rust: a provider streams by appending each delta to the block it names in one partial message,
 * which it pushes with every event. While the blocks stay in place, a delta crosses to Rust as the
 * delta and the fields around the content, and the Rust sink appends it to its copy; any other
 * event crosses whole and replaces that copy. Events pushed in one tick share the partial as it is
 * when they are read: the copy follows the deltas while the partial is ahead of it, and an event
 * whose delta the copy already holds crosses whole.
 */
export function streamEvents(sink) {
	let sent;
	let content;
	let blocks = [];
	// The length of each text or thinking block in the Rust copy.
	let lengths = [];
	const blockType = { text_delta: "text", thinking_delta: "thinking", toolcall_delta: "toolCall" };
	const sizeOf = (block) => (block?.type === "text" ? block.text : block?.type === "thinking" ? block.thinking : undefined)?.length;
	const appends = (event, partial) => {
		const type = blockType[event.type];
		if (type === undefined || typeof event.delta !== "string") return false;
		if (partial !== sent || partial.content !== content || partial.content.length !== blocks.length) return false;
		if (partial.content[event.contentIndex]?.type !== type) return false;
		for (let index = 0; index < blocks.length; index++) {
			const block = partial.content[index];
			if (block !== blocks[index]) return false;
			const size = sizeOf(block);
			const grown = index === event.contentIndex && type !== "toolCall" ? event.delta.length : 0;
			if (lengths[index] !== undefined && (size === undefined || lengths[index] + grown > size)) return false;
		}
		return true;
	};
	return (event) => {
		const partial = event?.partial;
		if (!(partial && Array.isArray(partial.content) && appends(event, partial))) {
			sent = partial;
			content = partial?.content;
			blocks = Array.isArray(content) ? [...content] : [];
			lengths = blocks.map(sizeOf);
			return call("stream.event", sink, event);
		}
		if (event.type !== "toolcall_delta") lengths[event.contentIndex] += event.delta.length;
		const { content: _, ...meta } = partial;
		const packed = { type: event.type, contentIndex: event.contentIndex, delta: event.delta, meta };
		if (event.type === "toolcall_delta") packed.arguments = partial.content[event.contentIndex].arguments ?? {};
		return call("stream.event", sink, packed);
	};
}

/** `undefined` for `null`, since JSON has no `undefined`. */
export function optional(value) {
	return value === null ? undefined : value;
}

// Signals Rust owns: Rust aborts them by id when its cancellation token fires.
const rustSignals = new Map();

export function signalFor(id) {
	if (id === undefined || id === null) return undefined;
	let controller = rustSignals.get(id);
	if (!controller) {
		controller = new AbortController();
		rustSignals.set(id, controller);
	}
	return controller.signal;
}

export function abortSignal(id, reason) {
	const controller = rustSignals.get(id);
	rustSignals.delete(id);
	controller?.abort(reason === undefined ? undefined : new Error(String(reason)));
}

export function releaseSignal(id) {
	rustSignals.delete(id);
}

/** Hand a JavaScript signal to Rust: the id of a token cancelled when the signal aborts. */
export function signalId(signal) {
	if (!signal) return undefined;
	const id = call("signal.create", signal.aborted);
	if (!signal.aborted) {
		signal.addEventListener("abort", () => call("signal.abort", id), { once: true });
	}
	return id;
}

export function errorMessage(error) {
	return error instanceof Error ? error.message : String(error);
}

export function errorStack(error) {
	return error instanceof Error ? error.stack : undefined;
}

// Callbacks Rust invokes by key (tool updates, `done` of custom UI, streamed provider events).
const callbacks = new Map();
let nextCallback = 1;

export function registerCallback(fn) {
	const key = nextCallback++;
	callbacks.set(key, fn);
	return key;
}

export function invokeCallback(key, ...args) {
	return callbacks.get(key)?.(...args);
}

export function releaseCallback(key) {
	callbacks.delete(key);
}
