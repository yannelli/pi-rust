//! Agent loop with tool calling and state management for the pi agent harness.

mod abort_grace;
pub mod agent;
pub mod agent_loop;
pub mod described;
pub mod hooks;
pub mod loop_runtime;
pub mod nested;
pub mod pending_namespace;
pub mod proxy;
pub mod registry;
mod tool_execution;
pub mod tool_model;
pub mod transcript;
pub mod types;
pub mod validate;

pub use abort_grace::{ABORT_GRACE, AbortClock};
pub use agent::{Agent, AgentHooks, AgentInitialState, AgentState, AsyncListener, Listener, QueueMode};
pub use agent_loop::{
    AfterToolCallFn, AgentContext, AgentLoopConfig, ApiKeyFn, BeforeToolCallFn, CallableToolsFn, ConvertToLlmFn,
    EventSink, MessageSource, MissingToolErrorFn, StreamFn, TransformContextFn, default_agent_identity,
    default_convert_to_llm, run_agent_loop, run_agent_loop_continue, sync_sink,
};
pub use described::{DescribedTool, with_description};
pub use hooks::{
    AgentEventHookFn, AgentLoopTurnUpdate, AgentRequestUpdate, AgentTurnContext, AgentTurnDecision, FinishTurnFn,
    PrepareNextTurnContext, PrepareNextTurnFn, PrepareRequestContext, PrepareRequestFn,
};
pub use nested::{
    ExecuteToolOptions, NESTED_CALL_LIMITS, NestedCallLimits, NestedCallRecorder, NestedCallSummary,
    NestedToolCallHost, NestedToolCallRunner, ToolContext, combine_usage,
};
pub use pending_namespace::{PendingNamespace, PendingReady, PendingSettle};
pub use proxy::{ProxyAssistantMessageEvent, ProxyStreamOptions, proxy_stream_fn, stream_proxy};
pub use registry::{ActivationFilter, RefreshOptions, ToolInfo, ToolRegistry};
pub use tool_execution::{RunToolCallOptions, run_tool_call};
pub use tool_model::{
    ToolAnnotations, ToolExposure, ToolLoadout, ToolLoadoutChanges, ToolNamespace, ToolReach, ToolReplay,
    normalize_prompt_guidelines, normalize_prompt_snippet,
};
pub use types::*;
pub use validate::validate_tool_arguments;
