// `@earendil-works/pi-ai/models`: upstream `models.ts`. Built-in providers come from
// `@earendil-works/pi-ai/providers/all`, which streams through Rust.
export * from "../pi-ai/src/models.ts";

/** Upstream `mergeHeaders`: `override` replaces headers of `base` whatever their case. */
export function mergeHeaders(base, override) {
	if (!base && !override) return undefined;
	const merged = { ...base };
	for (const [name, value] of Object.entries(override ?? {})) {
		const lowerName = name.toLowerCase();
		for (const existingName of Object.keys(merged)) {
			if (existingName.toLowerCase() === lowerName) delete merged[existingName];
		}
		merged[name] = value;
	}
	return merged;
}
