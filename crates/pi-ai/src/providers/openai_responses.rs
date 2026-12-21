//! OpenAI Responses (`POST {baseUrl}/responses`) with SSE streaming. Later system messages are
//! sent in place when `compat.supportsMidConvoSystemMessages` is set. Models with additional
//! tools declare every tool in `additional_tools` items and announce removals as text; tool
//! search models anchor additions as client tool search items.

mod background;
mod convert;
mod events;
mod persistent;
mod request;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_transcript;

use self::persistent::PersistentWire as Wire;
pub(crate) use self::request::{Compat, build_body, grammar_properties};
use self::request::{configuration_update_effort, persistent_wire, service_tier};
use crate::identity::identity_headers;
use crate::providers::common::{HttpRequest, endpoint, has_header, header_map_with, spawn_provider_stream};
use crate::providers::github_copilot::copilot_dynamic_headers;
use crate::registry::{ApiProvider, CacheRetention, StreamOptions};
use crate::simple_options::resolve_cache_retention;
use crate::stream::{AssistantMessageEventStream, error_stream};
use crate::transcript::{normalize_context_view, resolve_transcript_view};
use crate::types::{Context, Model, StopReason};

pub use self::background::settle_background_responses;
pub(crate) use self::background::spawn_background_stream;
pub(crate) use self::convert::{
    ConvertOptions, ConvertedInput, convert_input, convert_messages, responses_tool_support,
};
pub(crate) use self::events::{ResponsesStream, service_tier_multiplier};
pub(crate) use self::persistent::{DISABLED_EFFORT, PersistentWire, add_clock_tool, hosted_reasoning};

pub struct OpenAIResponses;

impl ApiProvider for OpenAIResponses {
    fn supports_system_messages(&self) -> bool {
        true
    }

    fn stream(&self, model: &Model, context: &Context, options: StreamOptions) -> AssistantMessageEventStream {
        let api_key = options.api_key.clone().filter(|key| !key.is_empty());
        let header_auth =
            ["authorization", "cf-aig-authorization"].iter().any(|name| has_header(model, &options, name));
        if api_key.is_none() && !header_auth {
            return error_stream(model, StopReason::Error, format!("No API key for provider: {}", model.provider));
        }
        let compat = Compat::resolve(model);
        let messages =
            resolve_transcript_view(normalize_context_view(context), compat.supports_mid_convo_system_messages);
        let built = grammar_properties(&messages, &compat)
            .and_then(|grammar| Ok((build_body(model, &messages, &options, &compat, &grammar)?, grammar)));
        let (body, grammar) = match built {
            Ok(built) => built,
            Err(error) => return error_stream(model, StopReason::Error, error),
        };
        let mut defaults = identity_headers(model, options.identity.as_ref());
        if let Some(key) = api_key {
            defaults.push(("authorization", format!("Bearer {key}")));
        }
        let mut overrides = copilot_dynamic_headers(model, &messages);
        let retention = resolve_cache_retention(options.cache_retention, &options.env);
        if let (Some(session), false) = (&options.session_id, retention == CacheRetention::None) {
            match compat.session_affinity_format.as_str() {
                "openrouter" => overrides.push(("x-session-id", session.clone())),
                format => {
                    if format == "openai" {
                        overrides.push(("session-id", session.clone()));
                    }
                    overrides.push(("x-client-request-id", session.clone()));
                }
            }
        }
        let request = HttpRequest {
            url: endpoint(&model.base_url, "/responses"),
            headers: header_map_with(defaults, overrides, model, &options),
            body,
        };
        let handler = ResponsesStream::new(model)
            .with_grammar_tool_input_properties(grammar)
            .with_service_tier_pricing(model, service_tier(model, &options))
            .with_provider_thinking_level(configuration_update_effort(model, &options, &compat))
            .with_persistent(persistent_wire(model, &options).is_some());
        if persistent_wire(model, &options) == Some(Wire::Hosted) {
            return background::spawn_background_stream(model, &options, request, handler, |error| error.message);
        }
        spawn_provider_stream(model, &options, request, handler)
    }
}
