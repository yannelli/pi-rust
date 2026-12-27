//! One ACP prompt, including its nested requests, cancellation, and final usage.
use super::connection::Incoming;
use super::render::Transcript;
use super::session::{Runtime, rpc};
use super::{ABORTED, host, steering, updates};
use crate::stream::MessageBuilder;
use crate::types::{ModelCost, StopReason, Usage};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

const PROMPT_TIMEOUT: Duration = Duration::from_secs(12 * 3600);
/// How long pi waits for the agent to end a cancelled turn.
const CANCEL_GRACE: Duration = Duration::from_secs(2);

/// [`host::AcpHost::turn_started`] or [`host::AcpHost::turn_ended`] on a blocking thread.
pub(super) async fn hook(runtime: &Runtime, started: bool) {
    let Some(host) = host::host().filter(|_| !runtime.client.read_only) else { return };
    let (pi_session, cwd) = (runtime.client.pi_session.clone(), runtime.client.cwd.clone());
    if let Err(error) = tokio::task::spawn_blocking(move || match started {
        true => host.turn_started(&pi_session, &cwd),
        false => host.turn_ended(&pi_session, &cwd),
    })
    .await
    {
        runtime.notice(&format!("ACP workspace tracking failed: {error}"));
    }
}

pub(super) async fn drive(
    out: &mut MessageBuilder,
    runtime: &mut Runtime,
    blocks: Vec<Value>,
    cost: &ModelCost,
    cancel: &CancellationToken,
) -> Result<StopReason, String> {
    let connection = runtime.connection.clone();
    let mut incoming = cancel.run_until_cancelled(connection.incoming.lock()).await.ok_or(ABORTED)?;
    runtime.client.checkpoints.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
    runtime.client.terminals.cancel = cancel.clone();
    let turn = CancellationToken::new();
    let _close_dialogs = turn.clone().drop_guard();
    let params = json!({"sessionId": runtime.session_id, "prompt": blocks});
    let prompt = connection.request("session/prompt", params, PROMPT_TIMEOUT);
    let mut prompt = std::pin::pin!(prompt);
    if cancel.is_cancelled() {
        return Err(ABORTED.into());
    }
    let initial = futures::poll!(&mut prompt);
    let mut steering = if !runtime.client.read_only && initial.is_pending() {
        steering::activate(
            &runtime.initialize,
            &runtime.agent.provider,
            &runtime.client.pi_session,
            &runtime.session_id,
            connection.clone(),
        )
    } else {
        None
    };
    let reply = async {
        match initial {
            std::task::Poll::Ready(reply) => reply,
            std::task::Poll::Pending => prompt.await,
        }
    };
    let mut prompt = std::pin::pin!(reply);
    let mut transcript = Transcript::default();
    let mut deadline: Option<Instant> = None;
    loop {
        let grace = async {
            match deadline {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            () = cancel.cancelled(), if deadline.is_none() => {
                steering.take();
                turn.cancel();
                connection.notify("session/cancel", json!({"sessionId": runtime.session_id}));
                deadline = Some(Instant::now() + CANCEL_GRACE);
            }
            () = grace => {
                runtime.process.shutdown().await;
                return Err(ABORTED.into());
            }
            event = incoming.recv() => match event {
                Some(event) => dispatch(out, runtime, &mut transcript, event, &turn, steering.as_ref()),
                None => {
                    let reason = connection.closed_reason().unwrap_or_else(|| format!("{} exited", runtime.agent.name));
                    let stderr = runtime.process.stderr_tail();
                    return Err(if stderr.is_empty() { reason } else { format!("{reason}\n{stderr}") });
                }
            },
            reply = &mut prompt => {
                // Injection and clear notifications can already be queued when the reply wins.
                while let Ok(event) = incoming.try_recv() {
                    dispatch(out, runtime, &mut transcript, event, &turn, steering.as_ref());
                }
                if let Some(guard) = steering.take() {
                    tokio::select! {
                        () = cancel.cancelled() => return Err(ABORTED.into()),
                        () = guard.finish() => {}
                    }
                }
                if cancel.is_cancelled() {
                    return Err(ABORTED.into());
                }
                transcript.flush_plan(out);
                let reply = reply.map_err(|error| rpc(&runtime.agent.name, error))?;
                let previous = runtime.cost_usd;
                runtime.cost_usd = transcript.cost_usd.or(previous);
                return finish(out, &transcript, &reply, cost, previous);
            }
        }
    }
}

/// An agent request goes to the client; a notification updates the reply.
fn dispatch(
    out: &mut MessageBuilder,
    runtime: &mut Runtime,
    transcript: &mut Transcript,
    event: Incoming,
    turn: &CancellationToken,
    steering: Option<&steering::Guard>,
) {
    if event.id.is_none()
        && event.method == "session/update"
        && let Some(guard) = steering
    {
        guard.observe(&event.params);
    }
    match event.id {
        Some(_) => runtime.callback(event, turn),
        None if runtime.notification(&event, false) => update(out, runtime, transcript, &event.params),
        _ => {}
    }
}

fn update(out: &mut MessageBuilder, runtime: &mut Runtime, transcript: &mut Transcript, params: &Value) {
    if params["sessionId"].as_str().is_some_and(|id| id != runtime.session_id) {
        return;
    }
    let update = &params["update"];
    let kind = update["sessionUpdate"].as_str().unwrap_or_default();
    if updates::apply(runtime, update) && kind != "usage_update" {
        return runtime.report();
    }
    let client = &runtime.client;
    if matches!(kind, "tool_call" | "tool_call_update") && !client.read_only {
        let mut checkpoints = client.checkpoints.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        checkpoints.tool_update(&client.pi_session, &client.cwd, update);
    }
    if kind == "agent_message_chunk"
        && let Some(id) = update["messageId"].as_str()
    {
        out.message_mut().response_id = Some(id.into());
    }
    if matches!(kind, "plan" | "plan_update" | "plan_removed") {
        transcript.plan.clone_from(&runtime.activity.plan);
    } else {
        transcript.update(out, update, &client.terminals);
    }
}

/// `previous` is the session cost before the turn; `usage_update` reports the session total.
fn finish(
    out: &mut MessageBuilder,
    transcript: &Transcript,
    reply: &Value,
    cost: &ModelCost,
    previous: Option<f64>,
) -> Result<StopReason, String> {
    let count = |key: &str| reply["usage"][key].as_u64().unwrap_or_default();
    let cache_read = count("cachedReadTokens");
    let mut usage = Usage {
        input: count("inputTokens").saturating_sub(cache_read),
        output: count("outputTokens"),
        cache_read,
        cache_write: count("cachedWriteTokens"),
        reasoning: reply["usage"]["thoughtTokens"].as_u64(),
        total_tokens: transcript.context_tokens.unwrap_or_else(|| count("totalTokens")),
        ..Usage::default()
    };
    usage.apply_cost(cost);
    if let Some(amount) = transcript.cost_usd {
        usage.cost.total = (amount - previous.unwrap_or_default()).max(0.0);
        usage.cost.total_from_provider = Some(true);
    }
    out.message_mut().usage = usage;
    match reply["stopReason"].as_str() {
        Some("cancelled") => Err(ABORTED.into()),
        Some("refusal") => Err("The agent refused the request".into()),
        Some("max_tokens" | "max_turn_requests") => Ok(StopReason::Length),
        _ => Ok(StopReason::Stop),
    }
}
