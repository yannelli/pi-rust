// Calls into the Rust extension host. `call` ops run synchronously on this thread; `callAsync`
// ops run on tokio and return promises. Values cross as JSON, so functions stay on this side.
import piHost from "pi:host";

export function call(op, ...args) {
	return piHost.call("ext.sync", op, ...args);
}

export function callAsync(op, ...args) {
	return piHost.call("ext.async", op, ...args);
}

/** Whether plain data `value` equals `copy`, a JSON copy of earlier plain data. */
function sameData(value, copy) {
	if (value === copy) return true;
	if (typeof value !== "object" || value === null || typeof copy !== "object" || copy === null) return false;
	const array = Array.isArray(value);
	if (array !== Array.isArray(copy)) return false;
	if (array) {
		if (value.length !== copy.length) return false;
		for (let index = 0; index < value.length; index++) {
			// JSON writes `undefined` items as `null`.
			if (!sameData(value[index] === undefined ? null : value[index], copy[index])) return false;
		}
		return true;
	}
	return sameFields(value, copy, undefined);
}

/** Whether the own fields of `value` other than `skip` and those that are `undefined` are `copy`'s. */
function sameFields(value, copy, skip) {
	const keys = Object.keys(value);
	let count = 0;
	for (let index = 0; index < keys.length; index++) {
		const key = keys[index];
		const item = value[key];
		if (key === skip || item === undefined) continue;
		count++;
		if (!sameData(item, copy[key])) return false;
	}
	return count === Object.keys(copy).length;
}

/** Whether the fields of `partial` other than `content` are `copy`, a JSON copy of them. */
function sameMeta(partial, copy) {
	return copy !== undefined && sameFields(partial, copy, "content");
}

/**
 * pi-rust: a provider streams by appending each delta to the block it names in one partial message,
 * which it pushes with every event. While the blocks stay in place, a delta crosses to Rust as the
 * delta, with the fields around the content only when they changed, and the Rust sink appends it to
 * its copy; any other event crosses whole and replaces that copy. Events pushed in one tick share
 * the partial as it is when they are read: the copy follows the deltas while the partial is ahead
 * of it, and an event whose delta the copy already holds crosses whole.
 *
 * Text and thinking deltas wait until this thread's turn ends and cross together, with the fields
 * around the content as they are then, as upstream consumers read them from the live partial; any
 * other event sends them first. Call `flush` on the returned function once the stream ends.
 */
export function streamEvents(sink) {
	let sent;
	let content;
	let blocks = [];
	// The fields around the content as the Rust copy has them, as JSON would carry them.
	let meta;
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
	// Text and thinking deltas waiting to cross: type, content index, and delta, flat.
	let queued = [];
	let scheduled = false;
	// The fields around the content, if they changed since they last crossed.
	const changedMeta = () => {
		if (sameMeta(sent, meta)) return null;
		const { content: _, ...fields } = sent;
		meta = JSON.parse(JSON.stringify(fields));
		return meta;
	};
	const flush = () => {
		scheduled = false;
		if (queued.length === 0) return;
		const batch = queued;
		queued = [];
		call("stream.deltas", sink, batch, changedMeta());
	};
	const send = (event) => {
		const partial = event?.partial;
		if (!(partial && Array.isArray(partial.content) && appends(event, partial))) {
			flush();
			sent = partial;
			content = partial?.content;
			blocks = Array.isArray(content) ? [...content] : [];
			lengths = blocks.map(sizeOf);
			meta = undefined;
			call("stream.event", sink, event);
			if (partial && typeof partial === "object") {
				const { content: _, ...fields } = partial;
				meta = JSON.parse(JSON.stringify(fields));
			}
			return;
		}
		if (event.type === "toolcall_delta") {
			// The arguments object may change later, so it crosses now.
			flush();
			const args = partial.content[event.contentIndex].arguments ?? {};
			call("stream.delta", sink, event.type, event.contentIndex, event.delta, changedMeta(), args);
			return;
		}
		lengths[event.contentIndex] += event.delta.length;
		queued.push(event.type, event.contentIndex, event.delta);
		if (!scheduled) {
			scheduled = true;
			setImmediate(flush);
		}
	};
	send.flush = flush;
	return send;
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
export const callbackCount = () => callbacks.size;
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
