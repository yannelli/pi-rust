// Members of `@earendil-works/pi-coding-agent` that need host functionality pi-rust does not
// expose to extensions: the CLI and run modes, the extension runtime, and the interactive UI.
import { unsupportedClass, unsupportedFunction } from "./unsupported.js";

export const createAgentSessionFromServices = unsupportedFunction("createAgentSessionFromServices");
export const createAgentSessionRuntime = unsupportedFunction("createAgentSessionRuntime");
export const createAgentSessionServices = unsupportedFunction("createAgentSessionServices");
export const discoverAndLoadExtensions = unsupportedFunction("discoverAndLoadExtensions");
export const main = unsupportedFunction("main");
export const resolveModelScopeWithDiagnostics = unsupportedFunction("resolveModelScopeWithDiagnostics");
export const runPrintMode = unsupportedFunction("runPrintMode");
export const runRpcMode = unsupportedFunction("runRpcMode");

// The public methods of upstream `AgentSession` (v1.6.0). pi-rust sessions do not inherit from
// this class, so a method an extension replaces here never runs.
const AGENT_SESSION_METHODS = [
	"subscribe", "dispose", "refreshContext", "setCacheWarmingMode", "getActiveToolNames",
	"getCallableToolNames", "getAllTools", "getToolDefinition", "setActiveToolsByName", "setScopedModels",
	"prompt", "steer", "followUp", "sendCustomMessage", "sendUserMessage", "clearQueue", "getSteeringMessages",
	"getFollowUpMessages", "abort", "waitForIdle", "setModel", "cycleModel", "setThinkingLevel",
	"cycleThinkingLevel", "getAvailableThinkingLevels", "supportsThinking", "setSteeringMode",
	"setFollowUpMode", "compact", "abortCompaction", "abortBranchSummary", "setAutoCompactionEnabled",
	"bindExtensions", "reload", "abortRetry", "setAutoRetryEnabled", "executeBash", "recordBashResult",
	"abortBash", "setSessionName", "navigateTree", "getUserMessagesForForking", "getSessionStats",
	"getContextUsage", "exportToHtml", "exportToJsonl", "summarizeForBugReport", "getLastAssistantText",
	"createReplacedSessionContext", "hasExtensionHandlers",
];

export const AgentSession = unsupportedClass("AgentSession", AGENT_SESSION_METHODS);
export const AgentSessionRuntime = unsupportedClass("AgentSessionRuntime");
export const ExtensionRunner = unsupportedClass("ExtensionRunner");
// pi-arnative wraps these at import time. The native UI does not use this prototype.
export const InteractiveMode = unsupportedClass("InteractiveMode", ["showPackageUpdateNotification", "setExtensionWidget"]);
export const RpcClient = unsupportedClass("RpcClient");
