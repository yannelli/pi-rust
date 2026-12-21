//! Background responses for hosted persistent reasoning (pi-rust extension). A persistent turn can
//! run for hours, longer than a connection lasts. A background stream sends keepalives, and a
//! dropped connection resumes after the last stored event with `starting_after` instead of starting
//! over. A closed connection does not stop a background response, so an abort or a failure cancels
//! it on the server before the stream ends.

use std::pin::Pin;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures::{Stream, StreamExt};
use serde_json::Value;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use super::ResponsesStream;
use crate::http::client_for_env;
use crate::providers::common::{HttpRequest, SseHandler};
use crate::registry::StreamOptions;
use crate::request::{SendOptions, apply_payload_hook, provider_response, send_request};
use crate::retry::ProviderRequestError;
use crate::sse::{SseEvent, sse_events};
use crate::stream::{AssistantMessageEventStream, MessageBuilder, event_channel};
use crate::types::{Model, StopReason};

/// Failed reconnects in a row before the stream gives up; a reconnect that delivers stored events
/// resets the count.
const MAX_RECONNECTS: u32 = 8;
const MAX_RECONNECT_DELAY: Duration = Duration::from_secs(30);
/// How long cleanup waits for the response id and then for the cancel request.
const CLEANUP_TIMEOUT: Duration = Duration::from_secs(5);

type Events = Pin<Box<dyn Stream<Item = Result<SseEvent, String>> + Send>>;

/// Background streams still running, so that an exiting process can let their cleanup finish.
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static SETTLED: LazyLock<Notify> = LazyLock::new(Notify::new);

struct Active;

impl Active {
    fn start() -> Self {
        ACTIVE.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        if ACTIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            SETTLED.notify_waiters();
        }
    }
}

/// Wait up to `timeout` for running background responses to finish, including the cancel request
/// an abort sends. Call it after aborting the session and before the process exits.
pub async fn settle_background_responses(timeout: Duration) {
    let settled = async {
        loop {
            let notified = SETTLED.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if ACTIVE.load(Ordering::SeqCst) == 0 {
                return;
            }
            notified.await;
        }
    };
    let _ = tokio::time::timeout(timeout, settled).await;
}

fn events_of(response: reqwest::Response) -> Events {
    Box::pin(sse_events(Box::pin(response.bytes_stream())))
}

/// `{responses}/{id}{suffix}` with the query of `responses_url` (Azure's `api-version`) kept.
fn response_url(responses_url: &str, id: &str, suffix: &str, extra_query: &str) -> String {
    let (path, query) = responses_url.split_once('?').unwrap_or((responses_url, ""));
    let query: Vec<&str> = [query, extra_query].into_iter().filter(|part| !part.is_empty()).collect();
    let separator = if query.is_empty() { "" } else { "?" };
    format!("{}/{id}{suffix}{separator}{}", path.trim_end_matches('/'), query.join("&"))
}

pub(crate) fn resume_url(responses_url: &str, id: &str, after: Option<u64>) -> String {
    let after = after.map(|sequence| format!("&starting_after={sequence}")).unwrap_or_default();
    response_url(responses_url, id, "", &format!("stream=true{after}"))
}

pub(crate) fn cancel_url(responses_url: &str, id: &str) -> String {
    response_url(responses_url, id, "/cancel", "")
}

/// How a background stream ended.
enum Exit {
    Finished,
    Failed(String),
    Aborted,
}

/// One read of the stream: the next event, or the abort.
enum Next {
    Aborted,
    Event(Option<Result<SseEvent, String>>),
}

async fn next_event(events: &mut Events, cancel: &CancellationToken) -> Next {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Next::Aborted,
        event = events.next() => Next::Event(event),
    }
}

/// Stream a background response: POST `request`, then follow the response across reconnects.
pub(crate) fn spawn_background_stream(
    model: &Model,
    options: &StreamOptions,
    mut request: HttpRequest,
    mut handler: ResponsesStream,
    format: fn(ProviderRequestError) -> String,
) -> AssistantMessageEventStream {
    let (sender, stream) = event_channel();
    let mut builder = MessageBuilder::new(model, sender);
    let (model, options) = (model.clone(), options.clone());
    stream.with_producer(async move {
        let body = std::mem::take(&mut request.body);
        request.body = apply_payload_hook(body, options.on_payload.as_ref(), &model).await;
        let _active = Active::start();
        // No header timeout and no abort inside the request: a request the server accepted after a
        // timeout or an abort would run on with nothing to cancel it.
        let keep_sending = CancellationToken::new();
        let send = SendOptions {
            env: &options.env,
            cancel: &keep_sending,
            timeout_ms: None,
            max_retries: options.max_retries.unwrap_or(0),
            max_retry_delay_ms: options.max_retry_delay_ms,
            no_retry_statuses: &[],
            label: None,
        };
        let client = client_for_env(&options.env);
        let cancel = options.cancel.clone();
        let sending = send_request(&request, &send);
        tokio::pin!(sending);
        let response = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                if let Ok(Ok(response)) = tokio::time::timeout(CLEANUP_TIMEOUT, &mut sending).await {
                    cancel_response(&client, &request, None, &mut events_of(response)).await;
                }
                return builder.fail(StopReason::Aborted, "Request was aborted");
            }
            result = &mut sending => match result {
                Ok(response) => response,
                Err(error) => return builder.fail(StopReason::Error, handler.error_message(format(error))),
            },
        };
        if let Some(hook) = &options.on_response {
            hook(&provider_response(&response), &model);
        }
        handler.start(&mut builder);
        builder.start();
        let mut events = events_of(response);
        let exit = follow(&mut events, &mut builder, &mut handler, &client, &request, &options, &model).await;
        if !matches!(exit, Exit::Finished) {
            let id = builder.message().response_id.clone();
            cancel_response(&client, &request, id, &mut events).await;
        }
        match exit {
            Exit::Aborted => builder.fail(StopReason::Aborted, "Request was aborted"),
            Exit::Failed(error) => builder.fail(StopReason::Error, handler.error_message(error)),
            Exit::Finished => match handler.end(&mut builder) {
                Ok(reason) => builder.finish(reason),
                Err(error) => builder.fail(StopReason::Error, handler.error_message(error)),
            },
        }
    })
}

/// Read events until a terminal response event, reconnecting after a dropped connection.
async fn follow(
    events: &mut Events,
    builder: &mut MessageBuilder,
    handler: &mut ResponsesStream,
    client: &reqwest::Client,
    request: &HttpRequest,
    options: &StreamOptions,
    model: &Model,
) -> Exit {
    let cancel = &options.cancel;
    let mut failures = 0;
    loop {
        let stored = handler.last_sequence();
        let dropped = loop {
            let event = match next_event(events, cancel).await {
                Next::Aborted => return Exit::Aborted,
                Next::Event(None) => break "the connection closed before the response finished".to_string(),
                // An oversized event fails again on every resume.
                Next::Event(Some(Err(error))) if error.contains("exceeds") => return Exit::Failed(error),
                Next::Event(Some(Err(error))) => break error,
                Next::Event(Some(Ok(event))) => event,
            };
            let data = event.data.trim();
            if !data.is_empty() && data != "[DONE]" {
                // Stored events are whole JSON; a cut frame means the connection dropped.
                let Ok(value) = serde_json::from_str::<Value>(data) else {
                    break "the connection dropped inside an event".to_string();
                };
                if let Some(hook) = &options.on_provider_stream_event {
                    hook(&value, model);
                }
            }
            if let Err(error) = handler.event(builder, event) {
                return Exit::Failed(error);
            }
            if handler.finished() {
                return Exit::Finished;
            }
        };
        let Some(id) = builder.message().response_id.clone() else { return Exit::Failed(dropped) };
        // Keepalives do not count as progress: only a new stored event resets the failures.
        failures = if handler.last_sequence() != stored { 1 } else { failures + 1 };
        *events = loop {
            if failures > MAX_RECONNECTS {
                return Exit::Failed(format!(
                    "Lost the background response {id} after {MAX_RECONNECTS} reconnects: {dropped}"
                ));
            }
            // The first reconnect is immediate; later ones back off.
            if failures > 1 {
                let delay = Duration::from_secs(1 << (failures - 2).min(5)).min(MAX_RECONNECT_DELAY);
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Exit::Aborted,
                    _ = tokio::time::sleep(delay) => {}
                }
            }
            let url = resume_url(&request.url, &id, handler.last_sequence());
            let resumed = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Exit::Aborted,
                resumed = client.get(&url).headers(request.headers.clone()).send() => resumed,
            };
            match resumed {
                Ok(response) if response.status().is_success() => break events_of(response),
                Ok(response)
                    if response.status().is_client_error() && !matches!(response.status().as_u16(), 408 | 429) =>
                {
                    let status = response.status();
                    return Exit::Failed(format!(
                        "Could not resume the background response {id} ({status}): {dropped}"
                    ));
                }
                _ => failures += 1,
            }
        };
    }
}

/// Cancel an unfinished background response, waiting a bounded time so that an exiting process
/// does not leave it running. Without an id yet, read the stream for `response.created` first.
async fn cancel_response(client: &reqwest::Client, request: &HttpRequest, id: Option<String>, events: &mut Events) {
    let find_id = async {
        while let Some(Ok(event)) = events.next().await {
            if let Ok(value) = serde_json::from_str::<Value>(&event.data)
                && let Some(id) = value.pointer("/response/id").and_then(Value::as_str)
            {
                return Some(id.to_string());
            }
        }
        None
    };
    let id = match id {
        Some(id) => Some(id),
        None => tokio::time::timeout(CLEANUP_TIMEOUT, find_id).await.ok().flatten(),
    };
    if let Some(id) = id {
        let cancel = client.post(cancel_url(&request.url, &id)).headers(request.headers.clone()).send();
        let _ = tokio::time::timeout(CLEANUP_TIMEOUT, cancel).await;
    }
}
