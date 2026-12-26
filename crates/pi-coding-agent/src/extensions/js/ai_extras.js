// Compat members of `@earendil-works/pi-ai` outside the embedded upstream files: the faux provider
// registered with the host API registry, the image and classifier APIs, and the Bedrock hooks.
import { registerApiProvider, unregisterApiProviders } from "./ai.js";
import { rustClassifier } from "./stream.js";
import { unsupportedFunction } from "./unsupported.js";
import { registerClassifierApiProvider } from "../pi-ai/src/classifier-api-registry.ts";
import { createFauxCore } from "../pi-ai/src/providers/faux.ts";

export {
	createFauxCore,
	fauxAssistantMessage,
	fauxProvider,
	fauxText,
	fauxThinking,
	fauxToolCall,
} from "../pi-ai/src/providers/faux.ts";
export { generateImages } from "../pi-ai/src/images.ts";
export { getImagesApiProvider, registerImagesApiProvider } from "../pi-ai/src/images-api-registry.ts";
export {
	generateImagesOpenRouter,
	getImageModel,
	getImageModels,
	getImageProviders,
	registerBuiltInImagesApiProviders,
} from "./ai_images.js";

/** Upstream compat `registerFauxProvider`: a faux core registered as a JavaScript API provider. */
export function registerFauxProvider(options = {}) {
	const core = createFauxCore(options);
	const sourceId = `faux-provider-${Math.random().toString(36).slice(2, 10)}`;
	registerApiProvider({ api: core.api, stream: core.stream, streamSimple: core.streamSimple }, sourceId);
	return {
		api: core.api,
		models: core.models,
		getModel: core.getModel,
		state: core.state,
		setResponses: core.setResponses,
		appendResponses: core.appendResponses,
		getPendingResponseCount: core.getPendingResponseCount,
		unregister() {
			unregisterApiProviders(sourceId);
		},
	};
}

export const setBedrockProviderModule = unsupportedFunction("setBedrockProviderModule");
export const setBedrockProviderLoader = unsupportedFunction("setBedrockProviderLoader");

export { getClassifierApiProvider, registerClassifierApiProvider } from "../pi-ai/src/classifier-api-registry.ts";

// The classifier APIs pi_ai::classify implements; upstream's `pi-decision` is not ported yet.
const BUILTIN_CLASSIFIER_APIS = ["typesafe-system-one", "cloudflare-workers-ai-system-one", "llama-cpp-classify", "openai-decisions"];

/** Upstream `registerBuiltInClassifierApiProviders`: the built-in classifier APIs, which run in Rust. */
export function registerBuiltInClassifierApiProviders() {
	for (const api of BUILTIN_CLASSIFIER_APIS) {
		registerClassifierApiProvider({ api, classify: rustClassifier.classify });
	}
}

registerBuiltInClassifierApiProviders();
