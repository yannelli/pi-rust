//! Unified streaming LLM API for the pi agent harness.

pub mod auth;
mod child_env;
pub mod classify;
pub mod env;
pub mod estimate;
pub mod http;
pub mod identity;
pub mod images;
pub mod json;
pub mod json_schema;
pub mod model_lists;
pub mod model_operations;
pub mod models;
pub mod overflow;
pub mod provider_options;
pub mod providers;
pub mod registry;
pub mod request;
pub mod retry;
pub mod session_resources;
pub mod simple_options;
pub mod sse;
pub mod stream;
pub mod streaming_json;
pub mod telemetry;
pub mod thinking_modes;
pub mod transcript;
pub mod types;
pub mod usage;

pub use classify::{
    ClassifierApi, ClassifierContext, ClassifierOptions, ClassifierResult, classifier_api, classify,
    register_classifier_api,
};
pub use env::get_env_api_key;
pub use identity::{
    ClientAttribution, ClientIdentity, PI_AI_VERSION, UPSTREAM_PI_VERSION, UserAgentMode, detailed_user_agent,
    format_user_agent, merge_client_identity, pi_attribution, pi_rust_attribution,
};
pub use images::{
    AssistantImages, ImagesApi, ImagesContext, ImagesOptions, generate_images, images_api, register_images_api,
};
pub use models::{MODELS_SCHEMA_JSON, ModelRegistry};
pub use overflow::{is_context_overflow, is_recoverable_length};
pub use provider_options::{
    AzureOptions, BedrockOptions, MfaCodeProvider, MfaPrompt, ReasoningSummary, ThinkingDisplay, VertexOptions,
    set_mfa_code_provider,
};
pub use providers::openai_responses::settle_background_responses;
pub use registry::{
    ApiProvider, CacheRetention, DeferredOptions, ProviderResponse, StreamOptions, ThinkingBudgets, Transport,
    api_provider, cancel_deferred, complete, fetch_deferred, http_client, payload_hook, register_api_provider, stream,
    stream_deferred, unregister_api_provider,
};
pub use request::RequestOptions;
pub use stream::{
    AssistantMessageEvent, AssistantMessageEventStream, DeltaEvents, EventSender, MessageBuilder, Partial,
    error_stream, event_channel,
};
pub use streaming_json::{JsonChange, JsonPath, PathSegment, StreamingJsonParser, ToolCallArgumentsStream};
pub use telemetry::AI_TELEMETRY_SCHEMA;
pub use types::*;
