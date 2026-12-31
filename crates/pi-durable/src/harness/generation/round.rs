//! Tool rounds of a generation (spec section 8.5): starting the round, the `tools` phase, and the abort handler.

use pi_ai::transcript::current_tools;
use pi_ai::{AssistantMessage, Message, ToolCall, UserContent, UserMessage};
use pi_chord::{Context, Json, JsonMap};

use super::classify::Request;
use super::{
    GenerationCheckpoint, GenerationHooks, append_assistant, calls_of, completed, convert_partial, create_generation,
    decode, hand_over, unanswered, waiting,
};
use crate::documents::encode;
use crate::entries::{ASSISTANT_ENTRY, RESET_ENTRY, TypedEntryDraft};
use crate::errors::{DurableError, DurableResult};
use crate::harness::agent::add_tools;
use crate::harness::inbox::{BoundaryAt, apply_boundary, prepare_boundary};
use crate::harness::live::{LIVE_DOC, LiveState, RunEnd, RunFailureReason, SlotStatus, ToolSlot, end_run};
use crate::harness::scheduler::TaskRuntime;
use crate::harness::settings::AfterFailedRun;
use crate::harness::tool::{ToolTaskInput, append_tool_result, harness_error, tool_task};
use crate::harness::types::{ToolControl, ToolExecutionMode};
use crate::ids::{ConversationId, EntryId, TaskId};
use crate::session::Tx;
use crate::tasks::TaskOptions;
use crate::types::{DraftHead, TaskOutcome, TaskRecord, TaskState};

/// A tool task for call `call_id`, owned by the generation; `unoffered` for a call to a tool its request did not offer.
async fn create_tool_task(
    tx: &Tx,
    owner: TaskId,
    assistant: EntryId,
    call_id: String,
    unoffered: Option<bool>,
) -> DurableResult<TaskId> {
    let input = encode(&ToolTaskInput::Model { assistant, call_id, unoffered })?;
    tx.create_task(tool_task(), input, TaskOptions::owned_by(owner)).await
}

/// Append the tool-calling answer and start its tool round in one commit (spec section 8.3): a tool task per call, in
/// call order, only the first now if sequential; a call to a tool not offered is flagged, settling `tool_unavailable`.
pub(super) async fn start_tool_round(
    runtime: &TaskRuntime,
    request: &Request,
    message: AssistantMessage,
    calls: Vec<ToolCall>,
    context: &Context,
) -> DurableResult<()> {
    let conversation_id = runtime.conversation_id();
    let messages = match &request.messages {
        Some(messages) => messages.clone(),
        None => runtime.context(conversation_id, context, Some(request.cutoff)).await?.messages,
    };
    let offered: Vec<String> = current_tools(&messages).into_iter().map(|tool| tool.name).collect();
    // Read as the round starts; a tool is resolved as its tool task resolves it.
    let tools = runtime.agent(context).await?.tools;
    let sequential = runtime.settings().tool_execution == ToolExecutionMode::Sequential
        || calls.iter().any(|call| {
            offered.contains(&call.name)
                && tools.iter().find(|tool| tool.name() == call.name).and_then(|tool| tool.execution_mode)
                    == Some(ToolExecutionMode::Sequential)
        });
    let owner = runtime.task_id();
    let change = move |tx: Tx, _| async move {
        let live = tx.doc(&LIVE_DOC, conversation_id).await?;
        let entry = append_assistant(&tx, conversation_id, &message).await?;
        let (mut slots, mut tasks, mut pending) = (Vec::new(), Vec::new(), Vec::new());
        for call in calls {
            let unoffered = (!offered.contains(&call.name)).then_some(true);
            let slot = ToolSlot { unoffered, ..ToolSlot::new(&call.id, &call.name, SlotStatus::Pending) };
            if sequential && !tasks.is_empty() {
                slots.push(slot);
                pending.push(call.id);
                continue;
            }
            let task_id = create_tool_task(&tx, owner, entry.id, call.id.clone(), unoffered).await?;
            tasks.push(task_id);
            slots.push(ToolSlot { task_id: Some(task_id), ..slot });
        }
        live.edit(|live| {
            live.generation = None;
            live.tools = Some(slots);
            // A tool round is one turn of the run (`AgentState::max_turns`).
            if let Some(run) = live.run.as_mut().filter(|run| run.task_id == owner) {
                run.turns += 1;
            }
        })?;
        let checkpoint = GenerationCheckpoint::Tools { assistant: entry.id, tools: tasks.clone(), pending };
        waiting(&checkpoint, tasks)
    };
    runtime.commit(change, context).await
}

pub(super) async fn tools_phase(task: TaskRecord, runtime: TaskRuntime, context: Context) -> DurableResult<()> {
    if crate::harness::live::cut_off_too_often(&task, &runtime) {
        return super::restart::end_cut_off(task, runtime, context).await;
    }
    let GenerationCheckpoint::Tools { assistant, tools, pending } = decode(&task)? else {
        return Err(DurableError::error("Generation checkpoint is not in phase tools"));
    };
    let Some((next, rest)) = pending.split_first() else {
        return finish_tool_round(&runtime, assistant, tools, &context).await;
    };
    // Sequential round: start the next call and wait for it.
    let (next, rest, owner, conversation_id) =
        (next.clone(), rest.to_vec(), runtime.task_id(), runtime.conversation_id());
    let change = move |tx: Tx, _| async move {
        let live = tx.doc(&LIVE_DOC, conversation_id).await?;
        let unstarted = |slot: &ToolSlot| slot.call_id == next && slot.task_id.is_none();
        let slots = live.get()?.tools.unwrap_or_default();
        let unoffered = slots.iter().find(|slot| unstarted(slot)).and_then(|slot| slot.unoffered);
        let task_id = create_tool_task(&tx, owner, assistant, next.clone(), unoffered).await?;
        live.edit(|live| {
            if let Some(slot) = live.tools.iter_mut().flatten().find(|slot| unstarted(slot)) {
                slot.task_id = Some(task_id);
            }
        })?;
        let mut tools = tools;
        tools.push(task_id);
        waiting(&GenerationCheckpoint::Tools { assistant, tools, pending: rest }, vec![task_id])
    };
    runtime.commit(change, &context).await
}

/// The round's tools are terminal: apply their controls, append a `handoff`'s reset, and then end the run at the final
/// boundary (`terminate`), end it like a failure at the conversation's turn limit (`turn_limit`), end it at a queued
/// reset, or hand it to the next generation at the post-tools boundary, in the handoff's new context when there is one.
async fn finish_tool_round(
    runtime: &TaskRuntime,
    assistant: EntryId,
    tools: Vec<TaskId>,
    context: &Context,
) -> DurableResult<()> {
    let conversation_id = runtime.conversation_id();
    let outcomes = runtime.outcomes(&tools, context).await?;
    let controls: Vec<(TaskId, Option<ToolControl>)> = tools
        .iter()
        .zip(outcomes)
        .map(|(id, outcome)| {
            let control = match outcome {
                TaskOutcome::Completed { result: Some(result) }
                    if result.get("kind").and_then(Json::as_str) != Some("nested") =>
                {
                    result.get("control").and_then(|control| control.deserialize_into::<ToolControl>().ok())
                }
                _ => None,
            };
            (*id, control)
        })
        .collect();
    let live: Option<LiveState> =
        runtime.snapshot(&LIVE_DOC, conversation_id, context).await?.map(|v| LIVE_DOC.decode(&v)).transpose()?;
    let slots = live.and_then(|live| live.tools).unwrap_or_default();
    let results: Vec<EntryId> = slots.iter().filter_map(|slot| slot.entry).collect();
    for hooks in runtime.hooks::<GenerationHooks>(context).await? {
        let Some(hook) = &hooks.after_tools else { continue };
        if let Err(error) = hook((assistant, results.clone()), runtime.clone(), context.clone()).await {
            runtime.hook_failed(&hooks, error)?;
        }
    }
    let control_of = |id: TaskId| controls.iter().find(|(task, _)| *task == id).and_then(|(_, c)| c.clone());
    // In call order, the slots' order; a slot without a task (faulted or orphaned before it got one) has no control.
    let ordered: Vec<Option<ToolControl>> = slots.iter().map(|slot| slot.task_id.and_then(control_of)).collect();
    // Every call of the round must ask to terminate.
    let terminate = !slots.is_empty() && ordered.iter().all(|c| c.as_ref().is_some_and(|c| c.terminate == Some(true)));
    let added: Vec<String> = ordered.iter().flatten().flat_map(|c| c.add_tools.clone().unwrap_or_default()).collect();
    // The last handoff in call order wins.
    let handoff = ordered.iter().rev().find_map(|c| c.as_ref().and_then(|c| c.handoff.clone()));
    // Read from the phase's agent, as every agent field; a `configure()` during the round applies at its end.
    let max_turns = runtime.agent(context).await?.max_turns;
    let (owner, core, runtime_) = (runtime.task_id(), runtime.scheduler.core.clone(), runtime.clone());
    let change = move |tx: Tx, _| async move {
        let mut boundary = prepare_boundary(&tx, conversation_id, &core.settings()).await?;
        if !added.is_empty() {
            add_tools(&tx, conversation_id, &added).await?;
        }
        let live = tx.doc(&LIVE_DOC, conversation_id).await?;
        let now = core.now();
        let done = RunEnd::Done { answer: assistant };
        if let Some(handoff) = handoff {
            // The handoff's reset precedes every queued item, so queued writes and selected steers land in its context.
            let message = Message::User(UserMessage { content: UserContent::Text(handoff), timestamp: now as i64 });
            let draft = TypedEntryDraft {
                model: Some(vec![message]),
                head: Some(DraftHead::SelfEntry),
                ..TypedEntryDraft::new(())
            };
            let entry = tx.append_typed_entry(&RESET_ENTRY, conversation_id, draft).await?;
            boundary.head = Some(entry.record.id);
        }
        let turns = live.get()?.run.filter(|run| run.task_id == owner).map_or(0, |run| run.turns);
        if terminate {
            let placed = apply_boundary(&tx, &mut boundary, BoundaryAt::Final, now).await?;
            end_live(&tx, &live, owner, done)?;
            if !placed.users.is_empty() {
                super::start_run(&tx, conversation_id, &live, placed.users, false).await?;
            }
        } else if max_turns.is_some_and(|max_turns| turns >= max_turns) {
            // The turn limit ends the run like a failure: `after_failed_run` decides the queued items, and a continue
            // resumes it on the round's results. The table was read for the boundary already, before any write.
            let policy = core.settings().after_failed_run;
            let boundary = (policy == AfterFailedRun::Continue).then_some(boundary);
            let detail = if turns == 1 { "1 turn".to_owned() } else { format!("{turns} turns") };
            let end = unanswered(RunFailureReason::TurnLimit, Some(&detail));
            super::end_failed_run(&tx, &runtime_, super::Failure { policy, boundary }, end).await?;
        } else {
            let placed = apply_boundary(&tx, &mut boundary, BoundaryAt::PostTools, now).await?;
            if placed.reset {
                // The queued reset cut the run's context before an answer.
                end_live(&tx, &live, owner, unanswered(RunFailureReason::Reset, None))?;
                if !placed.users.is_empty() {
                    super::start_run(&tx, conversation_id, &live, placed.users, true).await?;
                }
            } else {
                let successor = create_generation(&tx, conversation_id).await?;
                live.edit(|live| {
                    live.tools = None;
                    live.nested_tools = None;
                    if let Some(run) = live.run.as_mut().filter(|run| run.task_id == owner) {
                        run.inputs.extend(placed.users);
                    }
                    hand_over(live, owner, successor);
                })?;
            }
        }
        let mut result = JsonMap::new();
        result.insert("entryId", encode(&assistant)?);
        Ok(completed(Json::from(result)))
    };
    runtime.commit(change, context).await
}

fn end_live(tx: &Tx, live: &crate::session::Draft<LiveState>, owner: TaskId, end: RunEnd) -> DurableResult<()> {
    let mut state = live.get()?;
    end_run(tx, &mut state, owner, end)?;
    live.set(&state)
}

/// Runs after the round's tool tasks are terminal; calls never started get `aborted` results, unoffered ones
/// `tool_unavailable`.
pub(super) async fn abort(task: TaskRecord, runtime: TaskRuntime, context: Context) -> DurableResult<()> {
    let checkpoint = decode(&task)?;
    if let Some(poll) = super::restart::deferred_of(&checkpoint) {
        super::restart::cancel_deferred(&runtime, &poll, &context).await;
    }
    let unstarted = match &checkpoint {
        GenerationCheckpoint::Tools { assistant, pending, .. } => {
            let entry = runtime.typed_entry(&ASSISTANT_ENTRY, *assistant, &context).await?;
            calls_of(entry.as_ref().map(|entry| &entry.record), pending)
        }
        _ => Vec::new(),
    };
    let (owner, conversation_id, core) = (runtime.task_id(), runtime.conversation_id(), runtime.scheduler.core.clone());
    let change = move |tx: Tx, _| async move {
        abort_in(&tx, conversation_id, owner, unstarted, core.now()).await?;
        Ok(Some(TaskState::Terminal { outcome: TaskOutcome::Aborted { reason: None, result: None } }))
    };
    runtime.commit(change, &context).await
}

async fn abort_in(
    tx: &Tx,
    conversation_id: ConversationId,
    owner: TaskId,
    unstarted: Vec<ToolCall>,
    now: f64,
) -> DurableResult<()> {
    let draft = tx.doc(&LIVE_DOC, conversation_id).await?;
    let mut live = draft.get()?;
    convert_partial(tx, &mut live, conversation_id).await?;
    for call in unstarted {
        // A call its request did not offer could not have run either way.
        let slot = live.tools.iter().flatten().find(|slot| slot.call_id == call.id);
        let result = if slot.is_some_and(|slot| slot.unoffered == Some(true)) {
            harness_error("tool_unavailable", &format!("Tool {} is not available", call.name))
        } else {
            harness_error("aborted", &format!("Tool {} was aborted", call.name))
        };
        append_tool_result(tx, conversation_id, &call, &result, now, None).await?;
    }
    end_run(tx, &mut live, owner, unanswered(RunFailureReason::Aborted, None))?;
    draft.set(&live)
}
