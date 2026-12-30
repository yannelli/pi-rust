//! The `before_provider_request` replacement chain over each provider request body (upstream `providerPayload`).

use std::sync::Arc;

use pi_ai::Model;
use pi_ai::registry::OnPayloadFn;
use pi_chord::Context;
use serde_json::Value;

use super::GenerationHooks;
use crate::errors::DurableResult;
use crate::harness::scheduler::TaskRuntime;

/// One provider request body that pi-ai built, in the provider API's own format (`model.api`).
#[derive(Clone, Debug)]
pub struct ProviderRequest {
    pub model: Model,
    pub payload: Value,
}

/// The `on_payload` of a generation request: runs the chain each time pi-ai builds a body, such as a retry within one
/// attempt.
pub(super) fn provider_payload_hook(runtime: &TaskRuntime, context: &Context) -> OnPayloadFn {
    let (runtime, context) = (runtime.clone(), context.clone());
    Arc::new(move |payload: &Value, model: &Model| {
        let (runtime, context) = (runtime.clone(), context.clone());
        let request = ProviderRequest { model: model.clone(), payload: payload.clone() };
        // An error here means the invocation was signalled; the request ends with that signal, so the body no longer
        // matters.
        Box::pin(async move { provider_payload(&runtime, request, &context).await.ok() })
    })
}

async fn provider_payload(runtime: &TaskRuntime, request: ProviderRequest, context: &Context) -> DurableResult<Value> {
    let ProviderRequest { model, mut payload } = request;
    for hooks in runtime.hooks::<GenerationHooks>(context).await? {
        let Some(hook) = &hooks.before_provider_request else { continue };
        let request = ProviderRequest { model: model.clone(), payload: payload.clone() };
        match hook(request, runtime.clone(), context.clone()).await {
            Ok(Some(replaced)) => payload = replaced,
            Ok(None) => {}
            Err(error) => runtime.hook_failed(&hooks, error)?,
        }
    }
    Ok(payload)
}
