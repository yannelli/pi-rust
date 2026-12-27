//! Operations available to one tool invocation (upstream `ToolExecutionApi`). Every operation fails after the
//! invocation ends.

use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use futures::FutureExt;
use futures::future::{BoxFuture, Shared};
use pi_ai::JsonObject;
use pi_chord::{Context, Json};

use super::result::{check_key, fallback_result};
use super::{MADE_NESTED_CALLS, NESTED_CALL_DOC, NestedCallState};
use crate::documents::{DocFamilyToken, DocScope, DocToken, DocValue, RewindableDocScope};
use crate::env::{SharedEnv, ShellOutputSkip, ShellOutputWindow};
use crate::errors::{DurableError, DurableResult};
use crate::harness::output::{OutputBuffer, OutputChunk, OutputLimits};
use crate::harness::progress::Progress;
use crate::harness::registry::RegistrySnapshot;
use crate::harness::scheduler::{ConversationHandle, TaskRuntime};
use crate::harness::task::Task;
use crate::harness::tool_registration::ToolCaller;
use crate::harness::types::{Agent, NestedToolExecutionResult, ToolDiagnostic};
use crate::harness::util::{cancellation, lock, with_context};
use crate::ids::{ConversationId, EntryId, TaskId};
use crate::models::Models;
use crate::session::{DocumentWatch, Tx};
use crate::tasks::{TaskOptions, TaskOwnership};
use crate::types::TaskRecord;

/// What a running tool reported through its api: output, the last details, and diagnostics.
pub(crate) struct Reported {
    pub output: OutputBuffer,
    pub limits: OutputLimits,
    pub diagnostics: Vec<ToolDiagnostic>,
    pub details: Option<Json>,
}

pub(crate) type Admission = Shared<BoxFuture<'static, DurableResult<TaskId>>>;
pub(crate) type MemoCommit = Shared<BoxFuture<'static, DurableResult<()>>>;

/// State one execution shares between its api and the tool task.
pub(crate) struct CallState {
    pub reported: Mutex<Reported>,
    pub ended: AtomicBool,
    /// Nested call admissions this invocation started; cleanup waits for them.
    pub admissions: Mutex<Vec<Admission>>,
    /// Default keys: the order of this invocation's nested calls.
    pub sequence: AtomicU32,
    /// This attempt's commit of the `MADE_NESTED_CALLS` memo; a failed one is tried again by the next call.
    pub made_nested: Mutex<Option<MemoCommit>>,
    /// Whether the call reruns after a restart (`replay: safe`).
    pub resumes: bool,
}

/// Options of [`ToolExecutionApi::execute_tool`].
#[derive(Clone, Debug, Default)]
pub struct ExecuteToolOptions {
    /// The nested call's key; default its position among this invocation's nested calls.
    pub key: Option<String>,
    /// `Some(false)`: commit no running progress to the nested call's slot.
    pub progress: Option<bool>,
    /// The call names a tool of this namespace (`<namespace>__<tool>`) that may still arrive, as code mode calls a
    /// pending namespace's tools. The name resolves among the namespace's tools, the one of that exact name, else the
    /// only one that differs from it only in case and punctuation; the call runs, and hooks see it, under the tool's
    /// name. While the namespace is pending ([`ToolNamespace::pending`](crate::harness::ToolNamespace::pending)) and
    /// the tool is missing, the call parks until a registry change brings it, a minute at most from its first wait;
    /// then it fails `tool_unavailable`, saying whether the namespace is still connecting or has no such tool.
    pub namespace: Option<String>,
}

/// Operations available to one tool invocation; cheap to clone.
#[derive(Clone)]
pub struct ToolExecutionApi {
    pub task_id: TaskId,
    pub conversation_id: ConversationId,
    pub call_id: String,
    /// Who made this call: the model, or another tool through `execute_tool()`. No program reads the
    /// `structured_output` of a model's call, so a tool can skip costly work for its value there, never the value itself.
    pub caller: ToolCaller,
    /// Built by `HarnessOptions::env` for this call.
    pub env: Option<SharedEnv>,
    /// The tail this call's output keeps and the pace of its progress commits; `None` for head retention.
    pub output_window: Option<ShellOutputWindow>,
    pub(crate) runtime: TaskRuntime,
    pub(crate) state: Arc<CallState>,
    pub(crate) progress: Progress,
}

impl ToolExecutionApi {
    fn assert_live(&self) -> DurableResult<()> {
        if self.state.ended.load(Ordering::SeqCst) {
            return Err(DurableError::error(format!("Tool call {} has settled", self.call_id)));
        }
        Ok(())
    }

    /// The tool task's phase snapshot.
    pub fn registry(&self) -> RegistrySnapshot {
        self.runtime.registry()
    }

    /// The calling conversation's agent, as the tool task's phase resolved it.
    pub async fn agent(&self, context: &Context) -> DurableResult<Agent> {
        self.runtime.agent(context).await
    }

    pub fn models(&self) -> Arc<dyn Models> {
        self.runtime.models()
    }

    /// The Harness clock (`HarnessOptions::now`), for times a rerun after a restart compares against.
    pub fn now(&self) -> f64 {
        self.runtime.now()
    }

    /// Append running text output; it becomes the result's output when the result omits it.
    pub fn output(&self, chunk: &str) -> DurableResult<()> {
        self.push(OutputChunk::Text(chunk), None)
    }

    /// Append running byte output; `skipped` counts output omitted before the chunk (tail retention only).
    pub fn output_bytes(&self, chunk: &[u8], skipped: Option<ShellOutputSkip>) -> DurableResult<()> {
        self.push(OutputChunk::Bytes(chunk), skipped)
    }

    fn push(&self, chunk: OutputChunk<'_>, skipped: Option<ShellOutputSkip>) -> DurableResult<()> {
        self.assert_live()?;
        if lock(&self.state.reported).output.push(chunk, skipped)? {
            self.progress.mark();
        }
        Ok(())
    }

    /// The output kept so far, as the model will see it when the result omits output, and whether any was dropped.
    pub fn retained_output(&self) -> DurableResult<(String, bool)> {
        self.assert_live()?;
        let kept = lock(&self.state.reported).output.snapshot();
        Ok((kept.text, kept.dropped_bytes > 0))
    }

    /// Record a model-visible remark about this call.
    pub fn diagnostic(&self, diagnostic: ToolDiagnostic) -> DurableResult<()> {
        self.assert_live()?;
        lock(&self.state.reported).diagnostics.push(diagnostic);
        self.progress.mark();
        Ok(())
    }

    /// Replace running details; the last value becomes the result details when the result omits them.
    pub async fn details(&self, value: Json, context: &Context) -> DurableResult<()> {
        self.assert_live()?;
        if context.is_cancelled() {
            return Err(cancellation(context));
        }
        lock(&self.state.reported).details = Some(value);
        let committed = self.progress.mark_and_wait();
        let wait = async move { committed.await.unwrap_or(Ok(())) };
        with_context(wait, context).await
    }

    pub async fn commit<T, F, Fut>(&self, change: F, context: &Context) -> DurableResult<T>
    where
        T: Send + 'static,
        F: FnOnce(Tx) -> Fut + Send + 'static,
        Fut: Future<Output = DurableResult<T>> + Send + 'static,
    {
        self.runtime.commit_map(change, context).await
    }

    /// A commit of this call's task; `options` may defer storing it (`CommitPersistence`).
    pub async fn commit_with_options<T, F, Fut>(
        &self,
        change: F,
        context: &Context,
        options: crate::types::CommitOptions,
    ) -> DurableResult<T>
    where
        T: Send + 'static,
        F: FnOnce(Tx) -> Fut + Send + 'static,
        Fut: Future<Output = DurableResult<T>> + Send + 'static,
    {
        self.runtime.commit_map_with_options(change, context, options).await
    }

    pub async fn memo(&self, name: &str) -> DurableResult<Option<Json>> {
        self.runtime.memo(name).await
    }

    pub async fn memo_or(&self, name: &str, candidate: Json, context: &Context) -> DurableResult<Json> {
        self.runtime.memo_or(name, candidate, context).await
    }

    /// Create a task in one commit. A child of a tool that is not replay-safe is abandoned on restart.
    pub async fn create_task(
        &self,
        task: Task,
        input: Json,
        options: TaskOptions,
        context: &Context,
    ) -> DurableResult<TaskId> {
        let mut options = TaskOptions { conversation_id: None, ..options };
        if matches!(options.ownership, TaskOwnership::Task(_)) && !self.state.resumes {
            options.abandon_on_restart = true;
        }
        self.runtime.commit_map(move |tx| async move { tx.create_task(task, input, options).await }, context).await
    }

    pub async fn get_task(&self, id: TaskId, context: &Context) -> DurableResult<Option<TaskRecord>> {
        self.runtime.get_task(id, context).await
    }

    pub async fn wait_for_task(&self, id: TaskId, context: &Context) -> DurableResult<TaskRecord> {
        self.runtime.wait_for_task(id, context).await
    }

    pub async fn conversation(
        &self,
        id: ConversationId,
        context: &Context,
    ) -> DurableResult<Option<ConversationHandle>> {
        self.runtime.conversation(id, context).await
    }

    pub async fn snapshot<T: DocValue, S: DocScope>(
        &self,
        token: &DocToken<T, S>,
        owner: S::Owner,
        context: &Context,
    ) -> DurableResult<Option<Json>> {
        self.runtime.snapshot(token, owner, context).await
    }

    pub async fn family_snapshot<T: DocValue, I: DocValue, S: DocScope>(
        &self,
        token: &DocFamilyToken<T, I, S>,
        owner: S::Owner,
        key: &str,
        context: &Context,
    ) -> DurableResult<Option<Json>> {
        self.runtime.family_snapshot(token, owner, key, context).await
    }

    pub async fn snapshot_as_of<T: DocValue, S: RewindableDocScope>(
        &self,
        token: &DocToken<T, S>,
        conversation_id: ConversationId,
        at: EntryId,
        context: &Context,
    ) -> DurableResult<Option<Json>> {
        self.runtime.snapshot_as_of(token, conversation_id, at, context).await
    }

    /// A watch of a committed document; it stops when the tool's invocation ends.
    pub async fn watch_doc<T: DocValue, S: DocScope>(
        &self,
        token: &DocToken<T, S>,
        owner: S::Owner,
        context: &Context,
    ) -> DurableResult<Option<DocumentWatch>> {
        self.runtime.watch_doc(token, owner, context).await
    }

    /// Run tool `name` as a nested call of this one and wait for its result. Its call ID is `<callId>/<key>`.
    pub async fn execute_tool(
        &self,
        name: &str,
        args: JsonObject,
        context: &Context,
        options: ExecuteToolOptions,
    ) -> DurableResult<NestedToolExecutionResult> {
        self.assert_live()?;
        let key = match options.key {
            Some(key) => {
                check_key(&key)?;
                key
            }
            None => (self.state.sequence.fetch_add(1, Ordering::SeqCst) + 1).to_string(),
        };
        // The memo first, once per attempt.
        let memo = {
            let mut slot = lock(&self.state.made_nested);
            slot.get_or_insert_with(|| {
                let (runtime, memo_context) = (self.runtime.clone(), context.clone());
                let commit = async move {
                    runtime.memo_or(MADE_NESTED_CALLS, Json::from(true), &memo_context).await.map(|_| ())
                };
                commit.boxed().shared()
            })
            .clone()
        };
        let (runtime, parent, name_owned) = (self.runtime.clone(), self.call_id.clone(), name.to_owned());
        let abandon = !self.state.resumes;
        let admission_context = context.clone();
        let (state, call_key) = (self.state.clone(), key.clone());
        // Registered now, so cleanup waits for it.
        let admission: Admission = async move {
            if let Err(error) = memo.clone().await {
                let mut slot = lock(&state.made_nested);
                if slot.as_ref().is_some_and(|current| current.ptr_eq(&memo)) {
                    *slot = None;
                }
                return Err(error);
            }
            super::settle::start_nested_call(
                &runtime,
                &parent,
                &name_owned,
                args,
                &call_key,
                options.progress,
                options.namespace,
                abandon,
                &admission_context,
            )
            .await
        }
        .boxed()
        .shared();
        lock(&self.state.admissions).push(admission.clone());
        let id = admission.await?;
        let settled = self.runtime.wait_for_task(id, context).await?;
        let stored = self.runtime.family_snapshot(&NESTED_CALL_DOC, self.task_id, &key, context).await?;
        // A nested call the scheduler faulted or orphaned stored no result.
        match stored.map(|stored| stored.deserialize_into::<NestedCallState>()).transpose()?.and_then(|s| s.result) {
            Some(result) => Ok(result),
            None => Ok(fallback_result(id, name, settled.state.outcome())),
        }
    }
}
