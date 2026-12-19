//! Providers from extensions: JavaScript streams, OAuth, and model registration.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use pi_ai::auth::{AuthEvent, AuthInteraction, AuthPrompt, AuthResult, AuthType, Credential, LoginOptions};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::extensions::harness::{Setup, example, harness};

/// A stand-in for `@anthropic-ai/sdk` that streams one fixed text answer.
const FAKE_ANTHROPIC_SDK: &str = r#"
export default class Anthropic {
	constructor(options) {
		globalThis.anthropicOptions = options;
	}
	get messages() {
		return {
			stream(params) {
				globalThis.anthropicParams = params;
				const events = [
					{ type: "message_start", message: { usage: { input_tokens: 10, output_tokens: 0 } } },
					{ type: "content_block_start", index: 0, content_block: { type: "text", text: "" } },
					{ type: "content_block_delta", index: 0, delta: { type: "text_delta", text: "Hello from " } },
					{ type: "content_block_delta", index: 0, delta: { type: "text_delta", text: "fake Claude" } },
					{ type: "content_block_stop", index: 0 },
					{ type: "message_delta", delta: { stop_reason: "end_turn" }, usage: { input_tokens: 10, output_tokens: 5 } },
				];
				return {
					async *[Symbol.asyncIterator]() {
						for (const event of events) yield event;
					},
				};
			},
		};
	}
}
"#;

const SDK_PACKAGE: &str = r#"{"name": "@anthropic-ai/sdk", "type": "module", "main": "index.js"}"#;

#[tokio::test(flavor = "multi_thread")]
async fn custom_anthropic_provider_streams_through_its_sdk() {
    let h = harness(Setup {
        files: vec![
            ("custom-provider-anthropic/index.ts", example("custom-provider-anthropic/index.ts")),
            ("custom-provider-anthropic/package.json", example("custom-provider-anthropic/package.json")),
            ("custom-provider-anthropic/node_modules/@anthropic-ai/sdk/package.json", SDK_PACKAGE.into()),
            ("custom-provider-anthropic/node_modules/@anthropic-ai/sdk/index.js", FAKE_ANTHROPIC_SDK.into()),
        ],
        load: vec!["custom-provider-anthropic/index.ts"],
        ..Setup::default()
    })
    .await;
    assert_eq!(h.errors(), Vec::<String>::new());
    let runtime = h.session.model_runtime().clone();
    let model = runtime.get_model("custom-anthropic", "claude-sonnet-4-5").expect("registered model");
    assert_eq!(model.api, "custom-anthropic-api");
    runtime.set_runtime_api_key("custom-anthropic", "sk-test");
    h.session.set_model(model, false).await.unwrap();
    h.session.prompt("hi", Vec::new()).await.unwrap();
    assert_eq!(h.session.last_assistant_text().as_deref(), Some("Hello from fake Claude"));
    let usage = h.session.messages().iter().rev().find_map(|message| match message {
        pi_ai::Message::Assistant(assistant) => Some(assistant.usage),
        _ => None,
    });
    assert_eq!(usage.map(|usage| (usage.input, usage.output)), Some((10, 5)));
}

/// Answers prompts in order and records notifications.
#[derive(Default)]
struct Interaction {
    answers: Mutex<Vec<String>>,
    events: Mutex<Vec<String>>,
}

#[async_trait]
impl AuthInteraction for Interaction {
    async fn prompt(&self, prompt: AuthPrompt, _cancel: CancellationToken) -> AuthResult<String> {
        self.events.lock().unwrap().push(format!("prompt: {prompt:?}"));
        Ok(self.answers.lock().unwrap().remove(0))
    }

    fn notify(&self, event: AuthEvent) {
        self.events.lock().unwrap().push(format!("notify: {event:?}"));
    }
}

const OAUTH_PROVIDER: &str = r#"
import { createAssistantMessageEventStream } from "@earendil-works/pi-ai";

export default function (pi) {
	pi.registerProvider("echo-oauth", {
		baseUrl: "http://localhost:1",
		api: "echo-oauth-api",
		models: [{ id: "echo", name: "Echo", reasoning: false, input: ["text"], cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 }, contextWindow: 1000, maxTokens: 100 }],
		oauth: {
			name: "Echo OAuth",
			async login(callbacks) {
				callbacks.onAuth({ url: "https://example.test/auth" });
				callbacks.onDeviceCode({ userCode: "UC", verificationUri: "https://example.test/device", copyCodeOnConfirm: false });
				const code = await callbacks.onPrompt({ message: "Code?" });
				return { refresh: "r-" + code, access: "a-" + code, expires: Date.now() + 3600000 };
			},
			async refreshToken(credentials) {
				return credentials;
			},
			getApiKey: (credentials) => "key:" + credentials.access,
		},
		streamSimple(model, context, options) {
			const stream = createAssistantMessageEventStream();
			const message = {
				role: "assistant", content: [{ type: "text", text: "auth=" + options.apiKey }], api: model.api,
				provider: model.provider, model: model.id, stopReason: "stop", timestamp: Date.now(),
				usage: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, totalTokens: 0, cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0 } },
			};
			queueMicrotask(() => {
				stream.push({ type: "start", partial: message });
				stream.push({ type: "done", reason: "stop", message });
				stream.end(message);
			});
			return stream;
		},
	});
}
"#;

#[tokio::test(flavor = "multi_thread")]
async fn oauth_login_runs_the_extension_flow_and_its_key_reaches_requests() {
    let h =
        harness(Setup { files: vec![("oauth.js", OAUTH_PROVIDER.into())], load: vec!["oauth.js"], ..Setup::default() })
            .await;
    assert_eq!(h.errors(), Vec::<String>::new());
    let runtime = h.session.model_runtime().clone();
    let providers = runtime.login_providers(Some(AuthType::OAuth)).await;
    assert!(providers.iter().any(|provider| provider.id == "echo-oauth"), "{providers:?}");
    let interaction = Arc::new(Interaction { answers: Mutex::new(vec!["123".into()]), ..Interaction::default() });
    let credential = runtime
        .login("echo-oauth", AuthType::OAuth, interaction.as_ref(), &LoginOptions::default(), CancellationToken::new())
        .await
        .unwrap();
    let Credential::OAuth(oauth) = credential else { panic!("expected OAuth") };
    assert_eq!((oauth.access.as_str(), oauth.refresh.as_str()), ("a-123", "r-123"));
    let events = interaction.events.lock().unwrap().clone();
    assert!(events[0].contains("https://example.test/auth"), "{events:?}");
    let device = &events[1];
    assert!(device.contains("open_browser_on_confirm: None, copy_code_on_confirm: Some(false)"), "{events:?}");
    assert!(events[2].contains("Code?"), "{events:?}");
    let model = runtime.get_model("echo-oauth", "echo").unwrap();
    h.session.set_model(model, false).await.unwrap();
    h.session.prompt("hi", Vec::new()).await.unwrap();
    assert_eq!(h.session.last_assistant_text().as_deref(), Some("auth=key:a-123"));
}

/// A JavaScript provider that appends each delta to one partial and pushes it with each event,
/// recording a copy at each push. The first response yields after every event; the second pushes
/// every event before the first is read, so its events share the partial as it is when read.
const SNAPSHOT_PROVIDER: &str = r#"
import { createAssistantMessageEventStream } from "@earendil-works/pi-ai";
import { Type } from "typebox";

const zero = { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 };
const pushed = [];
let calls = 0;

function* steps(output, first) {
	yield { type: "start", partial: output };
	output.content.push({ type: "thinking", thinking: "" });
	yield { type: "thinking_start", contentIndex: 0, partial: output };
	for (const piece of ["a", "bb", "ccc"]) {
		output.content[0].thinking += piece;
		yield { type: "thinking_delta", contentIndex: 0, delta: piece, partial: output };
	}
	output.content.push({ type: "text", text: "" });
	yield { type: "text_start", contentIndex: 1, partial: output };
	for (let i = 0; i < 300; i++) {
		const delta = `t${i} `;
		output.content[1].text += delta;
		output.usage.output = i;
		yield { type: "text_delta", contentIndex: 1, delta, partial: output };
	}
	// An edit outside any delta shows from the next event that crosses whole.
	output.content[0].thinking += "!";
	yield { type: "text_end", contentIndex: 1, content: output.content[1].text, partial: output };
	if (first) {
		output.content.push({ type: "toolCall", id: "c", name: "probe", arguments: {} });
		yield { type: "toolcall_start", contentIndex: 2, partial: output };
		for (const [delta, args] of [['{"text":', {}], ['"x', { text: "x" }], ['y"}', { text: "xy" }]]) {
			output.content[2].arguments = args;
			yield { type: "toolcall_delta", contentIndex: 2, delta, partial: output };
		}
		output.stopReason = "toolUse";
	}
	yield { type: "done", reason: output.stopReason, message: output };
}

export default function (pi) {
	pi.registerTool({
		name: "probe", label: "Probe", description: "Echo", parameters: Type.Object({ text: Type.String() }),
		async execute(_id, params) { return { content: [{ type: "text", text: `echo ${params.text}` }], details: {} }; },
	});
	pi.registerCommand("pushed", { handler: async (_args, ctx) => ctx.ui.notify(JSON.stringify(pushed)) });
	pi.registerProvider("streamer", {
		baseUrl: "http://localhost:1", apiKey: "local", api: "streamer-api",
		models: [{ id: "s", name: "S", reasoning: false, input: ["text"], cost: zero, contextWindow: 100000, maxTokens: 100 }],
		streamSimple(model) {
			const stream = createAssistantMessageEventStream();
			const output = {
				role: "assistant", content: [], api: model.api, provider: model.provider, model: model.id,
				usage: { ...zero, totalTokens: 0, cost: { ...zero, total: 0 } }, stopReason: "stop", timestamp: 1,
			};
			const first = calls++ === 0;
			const push = (event) => {
				if (event.partial && event.type !== "start") pushed.push(JSON.stringify({ content: event.partial.content, output: event.partial.usage.output, first }));
				stream.push(event);
			};
			if (first) {
				(async () => {
					for (const event of steps(output, true)) {
						push(event);
						await new Promise((resolve) => setTimeout(resolve, 0));
					}
					stream.end(output);
				})();
			} else {
				queueMicrotask(() => {
					for (const event of steps(output, false)) push(event);
					stream.end(output);
				});
			}
			return stream;
		},
	});
}
"#;

#[tokio::test(flavor = "multi_thread")]
async fn javascript_provider_partials_reach_rust_as_they_were_at_each_event() {
    let h = harness(Setup {
        files: vec![("streamer.js", SNAPSHOT_PROVIDER.into())],
        load: vec!["streamer.js"],
        ..Setup::default()
    })
    .await;
    assert_eq!(h.errors(), Vec::<String>::new());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    h.session.subscribe(move |event| {
        if let pi_coding_agent::agent_session::AgentSessionEvent::Agent(pi_agent::AgentEvent::MessageUpdate {
            message,
            ..
        }) = event
            && let pi_ai::Message::Assistant(message) = message.as_ref()
        {
            let content = serde_json::to_value(&message.content).unwrap();
            sink.lock().unwrap().push((content, message.usage.output));
        }
    });
    let model = h.session.model_runtime().get_model("streamer", "s").expect("registered model");
    h.session.set_model(model, false).await.unwrap();
    h.session.prompt("go", Vec::new()).await.unwrap();
    h.session.prompt("/pushed", Vec::new()).await.unwrap();
    let calls = h.ui.calls();
    let pushed: Vec<String> =
        serde_json::from_str(calls.last().unwrap().strip_prefix("notify(info): ").unwrap()).unwrap();
    let pushed: Vec<serde_json::Value> = pushed.iter().map(|value| serde_json::from_str(value).unwrap()).collect();
    let seen = seen.lock().unwrap().clone();
    // Thinking and text with their deltas and the text's end, and the first response's tool call.
    assert_eq!((seen.len(), pushed.len()), (2 * 306 + 4, 2 * 306 + 4));
    let last = pushed.last().unwrap();
    for (index, ((content, output), pushed)) in seen.iter().zip(&pushed).enumerate() {
        if pushed["first"] == true {
            // Read as pushed: each partial as it was at its event.
            assert_eq!((content, json!(output)), (&pushed["content"], pushed["output"].clone()), "update {index}");
        } else {
            // All pushed before any was read: each partial as it is when read, the final one.
            assert_eq!(content, &last["content"], "update {index}");
        }
    }
    let text: String = (0..300).map(|i| format!("t{i} ")).collect();
    assert_eq!(h.session.last_assistant_text().as_deref(), Some(text.trim_end()));
}

/// Records every field of the message `message_update` handlers see.
const UPDATE_RECORDER: &str = r#"
const seen = [];
export default function (pi) {
	pi.on("message_update", (event) => {
		seen.push(JSON.stringify(event.message));
	});
	pi.registerCommand("seen", { handler: async (_args, ctx) => ctx.ui.notify(JSON.stringify(seen)) });
}
"#;

#[tokio::test(flavor = "multi_thread")]
async fn message_update_handlers_see_every_field_as_it_was_at_each_event() {
    // The provider bumps the usage with every text delta and not with thinking deltas, so the
    // fields around the content cross to the handlers' copy at some deltas and not at others.
    // Provider APIs register process-wide, so this one gets a name of its own.
    let provider = SNAPSHOT_PROVIDER.replace("\"streamer\"", "\"recorded\"").replace("streamer-api", "recorded-api");
    let h = harness(Setup {
        files: vec![("streamer.js", provider), ("recorder.js", UPDATE_RECORDER.into())],
        load: vec!["streamer.js", "recorder.js"],
        ..Setup::default()
    })
    .await;
    assert_eq!(h.errors(), Vec::<String>::new());
    let expected = Arc::new(Mutex::new(Vec::new()));
    let sink = expected.clone();
    h.session.subscribe(move |event| {
        if let pi_coding_agent::agent_session::AgentSessionEvent::Agent(pi_agent::AgentEvent::MessageUpdate {
            message,
            ..
        }) = event
        {
            sink.lock().unwrap().push(serde_json::to_value(message.as_ref()).unwrap());
        }
    });
    let model = h.session.model_runtime().get_model("recorded", "s").expect("registered model");
    h.session.set_model(model, false).await.unwrap();
    h.session.prompt("go", Vec::new()).await.unwrap();
    h.session.prompt("/seen", Vec::new()).await.unwrap();
    let calls = h.ui.calls();
    let seen: Vec<String> =
        serde_json::from_str(calls.last().unwrap().strip_prefix("notify(info): ").unwrap()).unwrap();
    let seen: Vec<serde_json::Value> = seen.iter().map(|message| serde_json::from_str(message).unwrap()).collect();
    let expected = expected.lock().unwrap().clone();
    assert_eq!(seen.len(), expected.len());
    assert!(expected.len() > 600, "{} updates", expected.len());
    let outputs: std::collections::BTreeSet<u64> =
        expected.iter().filter_map(|message| message["usage"]["output"].as_u64()).collect();
    assert!(outputs.len() > 250, "the usage changes along the stream");
    // JavaScript has one number type: `0.0` reaches the handlers as `0`.
    fn numbers_as_doubles(value: &serde_json::Value) -> serde_json::Value {
        match value {
            serde_json::Value::Number(number) => json!(number.as_f64()),
            serde_json::Value::Array(items) => items.iter().map(numbers_as_doubles).collect(),
            serde_json::Value::Object(fields) => {
                fields.iter().map(|(key, value)| (key.clone(), numbers_as_doubles(value))).collect()
            }
            other => other.clone(),
        }
    }
    for (index, (seen, expected)) in seen.iter().zip(&expected).enumerate() {
        assert_eq!(numbers_as_doubles(seen), numbers_as_doubles(expected), "update {index}");
    }
}
