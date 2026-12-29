//! SDK `createAgentSession({ customTools })`: definitions run in the caller's host with a context
//! of the child session, and win over extension tools and built-in tools of the same name.

use crate::extensions::harness;

use harness::{Harness, Setup, harness};
use pi_ai::providers::faux::FauxResponse;
use serde_json::{Value, json};

const PRELUDE: &str = r#"
import { createAgentSession, DefaultResourceLoader, getAgentDir, SessionManager, SettingsManager } from '@earendil-works/pi-coding-agent';
const settings = () => SettingsManager.inMemory({ retry: { enabled: false }, compaction: { enabled: false } });
const text = (value) => ({ content: [{ type: 'text', text: value }], details: {} });
"#;

async fn run(body: &str, responses: Vec<FauxResponse>) -> (Harness, Value) {
    let source = format!(
        "{PRELUDE}\nexport default pi => pi.registerCommand('custom', {{ handler: async (_args, ctx) => {{\n{body}\n}}}});\n"
    );
    let h =
        harness(Setup { files: vec![("custom.ts", source)], load: vec!["custom.ts"], responses, ..Setup::default() })
            .await;
    assert!(h.errors().is_empty(), "{:?}", h.errors());
    tokio::time::timeout(std::time::Duration::from_secs(30), h.session.prompt("/custom", Vec::new()))
        .await
        .expect("the command finishes")
        .unwrap();
    assert!(h.errors().is_empty(), "{:?}", h.errors());
    let data = h.entries().iter().find(|entry| entry["customType"] == "result").expect("result entry")["data"].clone();
    (h, data)
}

fn tool_result(messages: &Value, name: &str) -> Value {
    let found = messages
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["role"] == "toolResult" && message["toolName"] == name);
    found.cloned().unwrap_or(Value::Null)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_child_session_calls_a_custom_tool_in_the_caller_host() {
    let body = r#"
  const calls = [];
  const manager = SessionManager.inMemory(ctx.cwd);
  const echo = {
    name: 'echo_sdk', label: 'Echo', description: 'Echo the text', promptSnippet: 'Echo text back',
    parameters: { type: 'object', properties: { text: { type: 'string' } }, required: ['text'] },
    prepareArguments: (args) => ({ ...args, text: `${args.text}!` }),
    async execute(toolCallId, params, signal, onUpdate, toolCtx) {
      onUpdate?.(text('working'));
      calls.push({ toolCallId, params, aborted: signal?.aborted ?? null, cwd: toolCtx.cwd,
        sessionId: toolCtx.sessionManager.getSessionId(), tools: toolCtx.tools.map((tool) => tool.name) });
      return text(`echo: ${params.text}`);
    },
  };
  // As @tintinweb/pi-subagents: `modelRegistry` is not an upstream option, so it is ignored.
  const { session } = await createAgentSession({
    model: ctx.model, tools: ['echo_sdk'], customTools: [echo], sessionManager: manager, settingsManager: settings(),
    modelRegistry: ctx.modelRegistry, modelRuntime: ctx.modelRegistry.runtime,
  });
  const updates = [];
  session.subscribe((event) => { if (event.type === 'tool_execution_update') updates.push(event.partialResult.content[0].text); });
  const info = session.getAllTools().find((tool) => tool.name === 'echo_sdk');
  const active = session.getActiveToolNames();
  await session.prompt('use the tool');
  pi.appendEntry('result', { calls, updates, info, active, messages: session.messages, childId: manager.getSessionId(),
    parentId: ctx.sessionManager.getSessionId() });
  session.dispose();
"#;
    let responses =
        vec![FauxResponse::tool_call("call-1", "echo_sdk", json!({"text": "hi"})), FauxResponse::text("done")];
    let (h, data) = run(body, responses).await;
    let calls = data["calls"].as_array().unwrap();
    assert_eq!(calls.len(), 1, "{data}");
    assert_eq!(calls[0]["toolCallId"], "call-1");
    assert_eq!(calls[0]["params"], json!({"text": "hi!"}));
    assert_eq!(calls[0]["aborted"], false);
    assert_eq!(calls[0]["sessionId"], data["childId"]);
    assert_ne!(data["childId"], data["parentId"]);
    assert_eq!(calls[0]["tools"], json!(["echo_sdk"]));
    assert_eq!(data["updates"], json!(["working"]));
    assert_eq!(data["info"]["sourceInfo"], json!({"path": "<sdk:echo_sdk>", "source": "sdk"}));
    assert_eq!(data["active"], json!(["echo_sdk"]));
    assert_eq!(tool_result(&data["messages"], "echo_sdk")["content"][0]["text"], "echo: hi!");
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].tools.iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>(), ["echo_sdk"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn child_listeners_receive_each_tool_preview_and_call_identity() {
    let body = r#"
  const echo = { name: 'echo', label: 'Echo', description: 'Echo', parameters: { type: 'object' },
    execute: async () => text('ok') };
  const { session } = await createAgentSession({
    model: ctx.model, tools: ['echo'], customTools: [echo], sessionManager: SessionManager.inMemory(ctx.cwd),
    settingsManager: settings(),
  });
  const previews = [], thoughts = [], texts = [];
  let start, end;
  session.subscribe(event => {
    if (event.type !== 'message_update') return;
    const update = event.assistantMessageEvent;
    const block = update.partial.content[update.contentIndex];
    if (event.message.role !== 'assistant' || event.message.content !== update.partial.content)
      throw new Error('missing mirrored assistant message');
    if (update.type === 'thinking_delta') thoughts.push(block.thinking);
    if (update.type === 'text_delta') texts.push(block.text);
    if (update.type === 'toolcall_start') start = [Object.keys(update).sort(), block.id, block.name];
    if (update.type === 'toolcall_delta') previews.push([update.delta, JSON.stringify(block.arguments)]);
    if (update.type === 'toolcall_end') end = update.toolCall;
  });
  await session.prompt('test');
  pi.appendEntry('result', { start, end, previews, thoughts, texts });
  session.dispose();
"#;
    let args = json!({"items": [123456789, true, {"name": "abc\n🙂defghijklmnopqrstuvwxyz"}],
        "count": 123456789, "flag": false, "__proto__": {"item": "data"}});
    let mut call = FauxResponse::tool_call("call-1", "echo", args.clone());
    let FauxResponse::Message { content, .. } = &mut call else { unreachable!() };
    content.insert(
        0,
        pi_ai::ContentBlock::Thinking { thinking: "abcdefghijk".into(), thinking_signature: None, redacted: false },
    );
    let (_h, data) = run(body, vec![call, FauxResponse::text("1234567890")]).await;
    assert_eq!(data["start"], json!([["contentIndex", "partial", "type"], "call-1", "echo"]));
    assert_eq!(data["end"], json!({"type":"toolCall","id":"call-1","name":"echo","arguments":args}));
    assert_eq!(data["thoughts"], json!(["abcdefgh", "abcdefghijk"]));
    assert_eq!(data["texts"], json!(["12345678", "1234567890"]));
    let mut parser = pi_ai::ToolCallArgumentsStream::new();
    for preview in data["previews"].as_array().unwrap() {
        let partial: Value = serde_json::from_str(preview[1].as_str().unwrap()).unwrap();
        assert_eq!(partial.as_object().unwrap(), parser.append(preview[0].as_str().unwrap()));
    }
    assert_eq!(Value::Object(parser.finish().0), args);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn custom_tools_win_over_extension_and_built_in_tools() {
    let body = r#"
  const ran = [];
  const custom = (name) => ({
    name, label: name, description: `custom ${name}`, parameters: { type: 'object', properties: {} },
    async execute() { ran.push(`custom ${name}`); return text(`custom ${name}`); },
  });
  const loader = new DefaultResourceLoader({
    cwd: ctx.cwd, agentDir: getAgentDir(), settingsManager: settings(), noExtensions: true, noSkills: true,
    noPromptTemplates: true, noContextFiles: true,
    extensionFactories: [(api) => api.registerTool({
      name: 'shared', label: 'shared', description: 'extension shared', parameters: { type: 'object', properties: {} },
      async execute() { ran.push('extension shared'); return text('extension shared'); },
    })],
  });
  await loader.reload();
  const { session } = await createAgentSession({
    model: ctx.model, tools: ['read', 'shared'], customTools: [custom('read'), custom('shared')],
    resourceLoader: loader, sessionManager: SessionManager.inMemory(ctx.cwd), settingsManager: loader.settingsManager,
  });
  const infos = session.getAllTools().filter((tool) => tool.name === 'read' || tool.name === 'shared')
    .map((tool) => [tool.name, tool.description, tool.sourceInfo.path]);
  await session.prompt('call both');
  pi.appendEntry('result', { ran, infos, messages: session.messages });
  session.dispose();
"#;
    let responses = vec![
        FauxResponse::tool_calls(&[("call-read", "read", json!({})), ("call-shared", "shared", json!({}))]),
        FauxResponse::text("done"),
    ];
    let (_h, data) = run(body, responses).await;
    let mut ran: Vec<String> = serde_json::from_value(data["ran"].clone()).unwrap();
    ran.sort();
    assert_eq!(ran, ["custom read", "custom shared"]);
    assert_eq!(
        data["infos"],
        json!([["read", "custom read", "<sdk:read>"], ["shared", "custom shared", "<sdk:shared>"]])
    );
    assert_eq!(tool_result(&data["messages"], "read")["content"][0]["text"], "custom read");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn custom_tool_errors_reach_the_model_and_invalid_entries_throw() {
    let body = r#"
  const failing = {
    name: 'fails', label: 'fails', description: 'Always fails', parameters: { type: 'object', properties: {} },
    async execute() { throw new Error('custom failure'); },
  };
  const { session } = await createAgentSession({
    model: ctx.model, tools: ['fails'], customTools: [failing], sessionManager: SessionManager.inMemory(ctx.cwd),
    settingsManager: settings(),
  });
  await session.prompt('fail');
  let invalid;
  try { await createAgentSession({ model: ctx.model, customTools: [{ name: 'no_execute' }] }); }
  catch (error) { invalid = `${error.name}: ${error.message}`; }
  pi.appendEntry('result', { messages: session.messages, invalid });
  session.dispose();
"#;
    let responses = vec![FauxResponse::tool_call("call-f", "fails", json!({})), FauxResponse::text("done")];
    let (_h, data) = run(body, responses).await;
    let result = tool_result(&data["messages"], "fails");
    assert_eq!(result["isError"], true);
    assert_eq!(result["content"][0]["text"], "custom failure");
    assert_eq!(
        data["invalid"],
        "TypeError: Each createAgentSession.customTools entry needs a name and an execute function"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agent_before_tool_call_decides_top_level_calls_first() {
    let body = r#"
  const seen = [];
  const tool = (name, options = {}) => ({ name, label: name, description: `Run ${name}`,
    parameters: { type: 'object', properties: { text: { type: 'string' } } }, ...options,
    async execute(_id, params, _signal, _onUpdate, toolCtx) {
      seen.push([name, params.text]);
      if (name === 'outer') await toolCtx.executeTool('denied', { text: 'nested' });
      return text(`${name}: ${params.text}`);
    } });
  const { session } = await createAgentSession({ model: ctx.model,
    tools: ['allowed', 'denied', 'edited', 'thrown', 'outer', 'hidden'],
    customTools: ['allowed', 'denied', 'edited', 'thrown', 'outer'].map((name) => tool(name))
      .concat(tool('hidden', { defaultActive: false })),
    sessionManager: SessionManager.inMemory(ctx.cwd), settingsManager: settings() });
  const initial = session.agent.beforeToolCall ?? null;
  const gated = [];
  const hook = async (context) => {
    const { toolCall, args, assistantMessage } = context;
    gated.push([toolCall.type, toolCall.name, args.text, assistantMessage.role, context.context.messages.length > 0]);
    if (toolCall.name === 'denied') return { block: true, reason: 'not in scope' };
    if (toolCall.name === 'thrown') throw new Error('gate failed');
    if (toolCall.name === 'edited') args.text = 'changed';
    return undefined;
  };
  session.agent.beforeToolCall = hook;
  const same = session.agent.beforeToolCall === hook;
  const definition = (name) => {
    const found = session.getToolDefinition(name);
    return found ? [found.name, found.defaultActive ?? 'unset'] : null;
  };
  const definitions = ['allowed', 'hidden', 'missing'].map(definition);
  await session.prompt('use the tools');
  const queued = session.agent.hasQueuedMessages();
  session.agent.beforeToolCall = undefined;
  pi.appendEntry('result', { initial, same, gated, seen, definitions, queued,
    cleared: session.agent.beforeToolCall ?? null, messages: session.messages });
  session.dispose();
"#;
    let calls = [
        ("c1", "allowed", json!({"text": "a"})),
        ("c2", "denied", json!({"text": "b"})),
        ("c3", "edited", json!({"text": "c"})),
        ("c4", "thrown", json!({"text": "d"})),
        ("c5", "outer", json!({"text": "e"})),
    ];
    let responses = vec![FauxResponse::tool_calls(&calls), FauxResponse::text("done")];
    let (_h, data) = run(body, responses).await;
    assert_eq!(data["initial"], Value::Null);
    assert_eq!(data["same"], true);
    let names: Vec<&str> = calls.iter().map(|(_, name, _)| *name).collect();
    let gated: Vec<Value> = data["gated"].as_array().unwrap().iter().map(|call| call[1].clone()).collect();
    assert_eq!(gated, names, "nested calls skip the gate: {data}");
    assert_eq!(data["gated"][0], json!(["toolCall", "allowed", "a", "assistant", true]));
    let seen = json!([["allowed", "a"], ["edited", "changed"], ["outer", "e"], ["denied", "nested"]]);
    assert_eq!(data["seen"], seen);
    let denied = tool_result(&data["messages"], "denied");
    assert_eq!((denied["isError"].clone(), denied["content"][0]["text"].clone()), (json!(true), json!("not in scope")));
    let thrown = tool_result(&data["messages"], "thrown");
    assert_eq!(thrown["isError"], true);
    assert!(thrown["content"][0]["text"].as_str().unwrap().contains("gate failed"), "{thrown}");
    assert_eq!(data["definitions"], json!([["allowed", "unset"], ["hidden", false], null]));
    assert_eq!((data["queued"].clone(), data["cleared"].clone()), (json!(false), Value::Null));
}
