//! Synchronous context and action operations (upstream `ExtensionContextActions` and
//! `ExtensionActions`): reads of the session, its tree, and its models, plus the actions that
//! finish at once. Actions that run the agent continue in the background.

use std::sync::Arc;

use pi_agent::{AgentToolResult, ToolReach};
use pi_js::{HostValue, JsError};
use serde_json::{Map, Value, json};

use super::convert::prompt_options_from_json;
use super::ops::{Args, error};
use super::runner::{ExtensionError, ExtensionRunner};
use crate::agent_session::{AgentSession, ModelRuntime, lock};
use crate::session::SessionManager;

fn entry_json(entry: &crate::session::Entry) -> Value {
    let mut raw = entry.raw().clone();
    // Older files store a compaction checkpoint's `systemMessage` without a role (the
    // bare `SystemMessage`); hand extensions the form upstream writes so re-appending
    // what `getEntries()` returned cannot fail on the missing field.
    if raw.get("type").and_then(Value::as_str) == Some("compaction")
        && let Some(system) = raw.get_mut("systemMessage").and_then(Value::as_object_mut)
    {
        system.entry("role").or_insert_with(|| Value::String("system".to_string()));
    }
    Value::Object(raw)
}

/// pi-rust: the tree as flat nodes with child indexes, which `context.js` links into upstream's
/// nested `getTree()`. A nested reply is as deep as the session is long, and building, writing
/// and dropping it recursed once per level: quadratic time, then a stack overflow.
fn tree_json(manager: &SessionManager) -> Value {
    let tree = manager.get_tree();
    let nodes: Value = tree
        .nodes
        .iter()
        .map(|node| {
            let mut value = Map::new();
            value.insert("entry".into(), entry_json(node.entry));
            value.insert("children".into(), json!(node.children));
            if let Some(label) = &node.label {
                value.insert("label".into(), json!(label));
            }
            if let Some(timestamp) = &node.label_timestamp {
                value.insert("labelTimestamp".into(), json!(timestamp));
            }
            Value::Object(value)
        })
        .collect();
    let mut reply = Map::new();
    reply.insert("nodes".into(), nodes);
    reply.insert("roots".into(), json!(tree.roots));
    Value::Object(reply)
}

fn read_session(session: &AgentSession, method: &str, args: &Args) -> Result<Value, JsError> {
    read_manager(&session.session_manager(), method, args)
}

/// pi-rust `entriesSince(generation, count)`: the entries after the first `count`, which the
/// caller holds from `generation`, or all of them (`start` 0) when the entries were replaced.
/// The leaf comes in the same read, so it never names an entry the caller lacks.
fn entries_since(manager: &SessionManager, args: &Args) -> Value {
    let entries = manager.entries();
    let held = usize::try_from(args.u64(3)).unwrap_or(usize::MAX);
    let current = args.json(2).as_u64() == Some(manager.generation()) && held <= entries.len();
    let start = if current { held } else { 0 };
    let added: Value = entries[start..].iter().map(entry_json).collect();
    // Built by hand: `json!` would copy every entry once more.
    let mut reply = Map::new();
    reply.insert("generation".into(), json!(manager.generation()));
    reply.insert("start".into(), json!(start));
    reply.insert("entries".into(), added);
    reply.insert("leaf".into(), json!(manager.leaf_id()));
    Value::Object(reply)
}

/// `ctx.sessionManager` methods (upstream `ReadonlySessionManager`); method arguments start at 2.
pub(super) fn read_manager(manager: &SessionManager, method: &str, args: &Args) -> Result<Value, JsError> {
    Ok(match method {
        "getCwd" => json!(manager.cwd().display().to_string()),
        "getSessionDir" => json!(manager.session_dir().display().to_string()),
        "getSessionId" => json!(manager.id()),
        "getSessionFile" => json!(manager.file().map(|path| path.display().to_string())),
        "getLeafId" => json!(manager.leaf_id()),
        "getLeafEntry" => manager.leaf_entry().map(entry_json).unwrap_or(Value::Null),
        "getEntry" => manager.get_entry(&args.str(2)?).map(entry_json).unwrap_or(Value::Null),
        "getLabel" => json!(manager.get_label(&args.str(2)?)),
        "getBranch" => {
            let from = args.opt_str(2);
            manager.get_branch(from.as_deref()).into_iter().map(entry_json).collect()
        }
        "buildContextEntries" => manager.build_context_entries().into_iter().map(entry_json).collect(),
        "buildSessionProjection" => {
            let projection = manager.build_session_projection();
            let entries: Vec<Value> = projection
                .entries
                .iter()
                .map(|entry| json!({"sourceEntry": entry_json(entry.source), "messages": entry.messages}))
                .collect();
            json!({"entries": entries, "messages": projection.messages})
        }
        "buildSessionContext" => {
            let context = manager.build_session_context();
            let model = context.model.map(|(provider, model_id)| json!({"provider": provider, "modelId": model_id}));
            let level = context.thinking_level.map_or("off", |level| level.as_str());
            json!({"messages": context.messages, "model": model, "thinkingLevel": level})
        }
        "getHeader" => serde_json::to_value(manager.header_raw()).unwrap_or(Value::Null),
        "getEntries" => manager.entries().iter().map(entry_json).collect(),
        "findCustomMessageIds" => {
            let custom_type = args.str(2)?;
            let ids = args.json(3);
            let ids = ids
                .as_array()
                .filter(|ids| ids.iter().all(Value::is_string))
                .ok_or_else(|| JsError::type_error("Expected an array of string IDs"))?;
            json!(manager.find_custom_message_ids(&custom_type, ids.iter().filter_map(Value::as_str)))
        }
        "entriesSince" => entries_since(manager, args),
        "getTree" => tree_json(manager),
        "getSessionName" => json!(manager.session_name()),
        other => return Err(error(format!("Unknown session method: {other}"))),
    })
}

/// `ctx.modelRegistry` reads.
pub(super) fn read_models(
    runtime: &ModelRuntime,
    registered: impl FnOnce() -> Vec<String>,
    method: &str,
    args: &Args,
) -> Result<Value, JsError> {
    let of_type = |model: &pi_ai::Model, kind: &str| model.model_type.as_deref().unwrap_or("chat") == kind;
    Ok(match method {
        "getError" => json!(runtime.load_error()),
        "getAll" => json!(runtime.all_models()),
        "getAvailable" => json!(runtime.available_models()),
        "find" => json!(runtime.get_model(&args.str(2)?, &args.str(3)?)),
        "findOfType" => {
            let (kind, provider, id) = (args.str(2)?, args.str(3)?, args.str(4)?);
            let registry = runtime.registry();
            let found = registry
                .all_models()
                .iter()
                .find(|model| model.provider == provider && model.id == id && of_type(model, &kind));
            json!(found)
        }
        "getModelsOfType" | "getAvailableOfType" => {
            let (kind, provider) = (args.str(2)?, args.opt_str(3));
            let available = method == "getAvailableOfType";
            let models: Vec<_> = runtime
                .registry()
                .all_models()
                .iter()
                .filter(|model| {
                    of_type(model, &kind)
                        && provider.as_ref().is_none_or(|wanted| &model.provider == wanted)
                        && (!available || runtime.is_model_available(model))
                })
                .cloned()
                .collect();
            json!(models)
        }
        "hasConfiguredAuth" => json!(runtime.has_configured_auth(&args.str(2)?)),
        "isUsingOAuth" | "isUsingSubscription" => {
            let (provider, store) = (args.str(2)?, runtime.credential_store());
            let subscription = runtime.resolver().oauth(&provider).is_some_and(|oauth| oauth.is_subscription());
            let stored = block_on_fresh(async move { store.read(&provider).await });
            let oauth = matches!(stored, Some(Ok(Some(pi_ai::auth::Credential::OAuth(_)))));
            json!(oauth && (method == "isUsingOAuth" || subscription))
        }
        "getProviderDisplayName" => {
            let provider = args.str(2)?;
            json!(runtime.registry().provider_name(&provider).map(str::to_string).unwrap_or(provider))
        }
        "getProviderAuthStatus" => {
            let provider = args.str(2)?;
            match runtime.has_runtime_api_key(&provider) {
                true => json!({"configured": true, "source": "runtime"}),
                false => json!({"configured": runtime.has_configured_auth(&provider)}),
            }
        }
        "getProvider" => {
            let provider = args.str(2)?;
            let oauth = runtime.resolver().oauth(&provider);
            let registry = runtime.registry();
            if registry.has_provider(&provider) || oauth.is_some() {
                let mut auth = json!({});
                if let Some(oauth) = oauth {
                    auth["oauth"] = json!({"name": oauth.name(), "isSubscription": oauth.is_subscription(),
                        "loginLabel": oauth.login_label()});
                }
                json!({"id": provider, "name": registry.provider_name(&provider).unwrap_or(&provider), "auth": auth})
            } else {
                Value::Null
            }
        }
        "getRegisteredProviderIds" => json!(registered()),
        other => return Err(error(format!("Unknown model registry method: {other}"))),
    })
}

fn tool_infos(session: &AgentSession, names: &[String]) -> Value {
    let infos = session.all_tools();
    names.iter().filter_map(|name| infos.iter().find(|info| &info.name == name)).map(tool_info_json).collect()
}

/// Upstream `ScopedModel` entries `{ model, thinkingLevel? }`.
pub(crate) fn scoped_models_json(scoped: &[crate::model_resolver::ScopedModel]) -> Value {
    scoped
        .iter()
        .map(|scoped| {
            let mut value = json!({"model": scoped.model});
            if let Some(level) = scoped.thinking_level {
                value["thinkingLevel"] = json!(level.as_str());
            }
            value
        })
        .collect()
}

pub(crate) fn tool_info_json(info: &crate::agent_session::ToolInfo) -> Value {
    let mut value = json!({
        "name": info.name,
        "description": info.description,
        "parameters": info.parameters,
        "exposure": info.exposure,
        "sourceInfo": {"path": info.source_path, "source": info.source},
    });
    if let Some(schema) = &info.output_schema {
        value["outputSchema"] = schema.clone();
    }
    if !info.prompt_guidelines.is_empty() {
        value["promptGuidelines"] = json!(info.prompt_guidelines);
    }
    if let Some(namespace) = &info.namespace {
        value["namespace"] = json!(namespace);
    }
    value
}

/// A `getAllTools` entry. `reachesTools` is a function upstream; `api.js` turns the `true` here
/// into one.
fn all_tools_entry(info: &crate::agent_session::ToolInfo) -> Value {
    let mut value = tool_info_json(info);
    if info.reaches_tools {
        value["reachesTools"] = json!(true);
    }
    value
}

/// What `reachesTools` of a tool without extension JavaScript returns: `"all"`, the words, or null.
fn tool_reaches(session: &AgentSession, name: &str, input: &Value) -> Value {
    match session.tool(name).and_then(|tool| tool.reaches_tools(input)) {
        Some(ToolReach::All) => json!("all"),
        Some(ToolReach::Words(words)) => json!(words),
        None => Value::Null,
    }
}

fn report(runner: &ExtensionRunner, event: &str) -> impl Fn(anyhow::Error) + Send + 'static {
    let weak = Arc::downgrade(&runner.this());
    let event = event.to_string();
    move |failure| {
        if let Some(runner) = weak.upgrade() {
            let error = format!("{failure:#}");
            runner.emit_error(ExtensionError {
                extension_path: "<runtime>".into(),
                event: event.clone(),
                error,
                stack: None,
            });
        }
    }
}

/// `pi.*` actions that finish synchronously, and the ones that start background work.
fn action(runner: &ExtensionRunner, session: &Arc<AgentSession>, name: &str, args: &Args) -> Result<Value, JsError> {
    let done = Value::Null;
    match name {
        "sendMessage" => {
            let (message, options) = (args.json(1), args.json(2));
            let on_error = report(runner, "send_message");
            if let Some(run) = session.send_extension_message(message, &options).map_err(error)? {
                let busy = session.begin_extension_prompt();
                tokio::spawn(async move {
                    let result = run.await;
                    drop(busy);
                    if let Err(failure) = result {
                        on_error(failure);
                    }
                });
            }
            Ok(done)
        }
        "sendUserMessage" => {
            let (content, options) = (args.json(1), args.json(2));
            let on_error = report(runner, "send_user_message");
            let session = session.clone();
            let busy = session.begin_extension_prompt();
            tokio::spawn(async move {
                let result = session.send_extension_user_message(content, &options, busy.epoch()).await;
                drop(busy);
                if let Err(failure) = result {
                    on_error(failure);
                }
            });
            Ok(done)
        }
        "appendEntry" => {
            let data = Some(args.json(2)).filter(|data| !data.is_null());
            session.append_custom_entry(&args.str(1)?, data);
            Ok(done)
        }
        "appendUsage" => {
            session.append_extension_usage(&args.json(1));
            Ok(done)
        }
        "setSessionName" => session.set_session_name(&args.str(1)?).map(|_| done).map_err(error),
        "getSessionName" => Ok(json!(session.session_name())),
        "setLabel" => session.set_label(&args.str(1)?, args.opt_str(2).as_deref()).map(|_| done).map_err(error),
        "getActiveTools" => Ok(json!(session.active_tool_names())),
        "getAllTools" => Ok(session.all_tools().iter().map(all_tools_entry).collect()),
        "toolReaches" => Ok(tool_reaches(session, &args.str(1)?, &args.json(2))),
        "pendingNamespaces" => {
            Ok(session.pending_namespaces().into_iter().map(|pending| json!(pending.namespace)).collect())
        }
        "getSettings" => Ok(serde_json::to_value(session.settings().settings()).unwrap_or(Value::Null)),
        "setSettings" => {
            let scope = match args.str(1)?.as_str() {
                "global" => crate::settings::SettingsScope::Global,
                "project" => crate::settings::SettingsScope::Project,
                other => return Err(error(format!("Unknown settings scope: {other}"))),
            };
            let value = Some(args.json(3)).filter(|value| !value.is_null());
            session.settings().set_extension_namespace(scope, &args.str(2)?, value).map(|()| done).map_err(error)
        }
        "setActiveTools" => {
            let names: Vec<String> = serde_json::from_value(args.json(1)).unwrap_or_default();
            session.set_active_tools_by_name(&names);
            Ok(done)
        }
        "getCommands" => Ok(session.extension_command_infos()),
        "getThinkingLevel" => Ok(json!(session.thinking_level().as_str())),
        "setThinkingLevel" => {
            let level = crate::model_resolver::parse_thinking_level(&args.str(1)?)
                .ok_or_else(|| error("Invalid thinking level"))?;
            session.set_thinking_level(level, true);
            Ok(done)
        }
        other => Err(error(format!("Unknown action: {other}"))),
    }
}

fn context(runner: &ExtensionRunner, session: &Arc<AgentSession>, name: &str, args: &Args) -> Result<Value, JsError> {
    let target = args.u64(0);
    let runner = runner.target_runner(target);
    Ok(match name {
        "assertActive" if runner.is_stale() => {
            return Err(error("This extension ctx is stale after session replacement or reload."));
        }
        "assertActive" => Value::Null,
        "mode" => json!(runner.mode().as_str()),
        "hasUI" => json!(runner.mode().has_ui()),
        "cwd" => json!(session.cwd().display().to_string()),
        "model" => json!(session.model()),
        "scopedModels" => scoped_models_json(&session.scoped_models()),
        "thinkingLevel" => json!(session.thinking_level().as_str()),
        "isIdle" => json!(session.is_idle_for_extensions()),
        "isProjectTrusted" => json!(session.settings().is_project_trusted()),
        "signal" => match session.agent().signal() {
            Some(token) => json!(runner.signal_for(&token)),
            None => Value::Null,
        },
        "abort" => {
            match runner.bindings().abort {
                Some(abort) => abort(),
                None => session.request_abort(),
            }
            Value::Null
        }
        "hasPendingMessages" => json!(session.pending_message_count() > 0),
        "shutdown" => {
            let then = args.json(1);
            let next = (!then.is_null())
                .then(|| serde_json::from_value(then))
                .transpose()
                .map_err(|err| error(format!("ctx.shutdown: invalid then: {err}")))?;
            if let Some(shutdown) = runner.bindings().shutdown {
                shutdown(next);
            }
            Value::Null
        }
        "contextUsage" => match session.context_usage() {
            Some(usage) => {
                json!({"tokens": usage.tokens, "contextWindow": usage.context_window, "percent": usage.percent})
            }
            None => Value::Null,
        },
        "contextBreakdown" => session.context_breakdown().to_json(),
        "systemPrompt" => json!(session.system_prompt()),
        "systemPromptOptions" => session.extension_prompt_options(),
        other => return Err(error(format!("Unknown context property: {other}"))),
    })
}

pub(crate) fn sync(runner: &ExtensionRunner, op: &str, args: &Args) -> Result<HostValue, JsError> {
    let (group, name) = op.split_once('.').unwrap_or((op, ""));
    let value = match (group, name) {
        ("tool", "update") => {
            let callback = lock(&runner.updates).get(&args.u64(0)).cloned();
            if let (Some(callback), Ok(partial)) = (callback, serde_json::from_value::<AgentToolResult>(args.json(1))) {
                callback(partial);
            }
            Value::Null
        }
        ("session", "write") => super::replace::write(runner, args)?,
        ("session", "queueSwitch") => {
            let session = runner.target_session(args.u64(0))?;
            session.queue_start_switch(std::path::PathBuf::from(args.str(1)?)).map_err(error)?;
            Value::Null
        }
        // `project_trust` handlers run before a session exists.
        ("ctx", "mode") if args.u64(0) == 0 => json!(runner.mode().as_str()),
        ("ctx", "hasUI") if args.u64(0) == 0 => json!(runner.mode().has_ui()),
        ("ctx", "cwd") if args.u64(0) == 0 && runner.session().is_none() => json!(runner.cwd().display().to_string()),
        ("prompt", "build") => {
            let options = prompt_options_from_json(&args.json(0), runner.cwd());
            json!(crate::system_prompt::render_system_prompt(&options).map_err(error)?)
        }
        // `turn_end` and `agent_before_settle` of this runtime's session: kind, then drafts.
        ("boundary", "plan") => {
            let session = runner.session().ok_or_else(|| error("No session"))?;
            session.boundary_plan(&args.str(0)?, &args.json(1)).map_err(error)?
        }
        ("boundary", "check") => {
            let session = runner.session().ok_or_else(|| error("No session"))?;
            session.boundary_check(&args.json(1)).map_err(error)?;
            Value::Null
        }
        _ => {
            let target = args.u64(0);
            let session = runner.target_session(target)?;
            match group {
                "ctx" => context(runner, &session, name, args)?,
                "session" => read_session(&session, &args.str(1)?, args)?,
                "models" if name == "contextProvider" => {
                    // A withSession context can outlive its worker. Provider callbacks and the
                    // registered config belong to the worker of the replacement session.
                    let bound =
                        session.extension_runner().ok_or_else(|| error("No extension runner for target session"))?;
                    if std::ptr::eq(runner, bound.as_ref()) {
                        return Err(error("Provider operation requires a different session worker"));
                    }
                    let call = bound.call_json("contextProvider", vec![args.json(1), args.json(2), args.json(3)]);
                    block_on_fresh(call).ok_or_else(|| error("Could not call the target session worker"))??
                }
                "models" => {
                    let registered =
                        || session.extension_runner().map(|runner| runner.provider_ids()).unwrap_or_default();
                    read_models(session.model_runtime(), registered, &args.str(1)?, args)?
                }
                "tools" if name == "callable" => tool_infos(&session, &session.callable_tool_names()),
                "action" => action(runner, &session, name, args)?,
                _ => return Err(error(format!("Unknown host operation: {op}"))),
            }
        }
    };
    Ok(HostValue::Json(value))
}

/// Run `future` to completion on a private runtime, for synchronous reads from the JavaScript
/// thread; `None` when no runtime could start.
pub(crate) fn block_on_fresh<F: std::future::Future + Send>(future: F) -> Option<F::Output>
where
    F::Output: Send,
{
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
                Some(runtime.block_on(future))
            })
            .join()
            .ok()
            .flatten()
    })
}

#[cfg(test)]
mod tests {
    use pi_js::HostValue;
    use serde_json::{Value, json};

    use super::{Args, read_manager};
    use crate::session::{NewSessionOptions, SessionManager};

    /// The `entriesSince` result and the ids of its entries.
    fn since(manager: &SessionManager, generation: &Value, held: usize) -> (Value, Vec<String>) {
        let args = [json!(0), json!("entriesSince"), generation.clone(), json!(held)];
        let args = Args(args.into_iter().map(HostValue::Json).collect());
        let result = read_manager(manager, "entriesSince", &args).unwrap();
        let ids = result["entries"].as_array().unwrap().iter().map(|entry| entry["id"].as_str().unwrap().into());
        let ids = ids.collect();
        (result, ids)
    }

    #[test]
    fn entries_since_sends_the_new_entries_until_the_entries_are_replaced() {
        let mut manager = SessionManager::in_memory(std::path::Path::new("/work"));
        let first = manager.append_custom_entry("a", None).unwrap();
        let (all, ids) = since(&manager, &Value::Null, 0);
        assert_eq!((all["start"].clone(), ids), (json!(0), vec![first.clone()]));
        let generation = all["generation"].clone();
        assert_eq!(since(&manager, &generation, 1).1, Vec::<String>::new());
        let second = manager.append_custom_entry("b", None).unwrap();
        let (added, ids) = since(&manager, &generation, 1);
        assert_eq!(added["leaf"], json!(second));
        assert_eq!((added["start"].clone(), ids), (json!(1), vec![second]));
        // A leaf move appends nothing, but the next read reports it.
        manager.branch(&first).unwrap();
        assert_eq!(since(&manager, &generation, 2).0["leaf"], json!(first));

        manager.new_session(NewSessionOptions::default()).unwrap();
        let third = manager.append_custom_entry("c", None).unwrap();
        let (replaced, ids) = since(&manager, &generation, 1);
        assert_ne!(replaced["generation"], generation);
        assert_eq!((replaced["start"].clone(), ids), (json!(0), vec![third]));
    }
}
