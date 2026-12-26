//! Upstream pi-ai and pi-tui exports that extensions import: cache warming, the classifier API
//! registry, `mergeHeaders`, the Bedrock loader hook, and the pi-tui program resume protocol.

use crate::extensions::harness;
use crate::sdk_utilities::json_server;

use harness::{Setup, harness};
use serde_json::json;

const EXPORTS: &str = r#"
import * as ai from '@earendil-works/pi-ai/compat';
import * as main from '@earendil-works/pi-ai';
import { mergeHeaders } from '@earendil-works/pi-ai/models';
import { getBuiltinClassifierModels } from '@earendil-works/pi-ai/providers/all';
import * as tui from '@earendil-works/pi-tui';
import * as legacyTui from '@mariozechner/pi-tui';

const thrown = (fn) => { try { fn(); return 'none'; } catch (error) { return error.code ? `${error.code}: ${error.message}` : error.message; } };

export default function (pi) {
  pi.registerCommand('exports', { handler: async () => {
    const priced = { api: 'openai-completions', cost: { input: 3, output: 15, cacheRead: 0.3, cacheWrite: 3.75 } };
    const decision = (phase) => ai.evaluateCacheWarming(priced, 100000, phase).action;
    const typesafe = { ...getBuiltinClassifierModels('typesafe')[0], baseUrl: '__BASE__/v1/' };
    const questions = { approved: { type: 'bool', instructions: 'Approved?', criteria: { true: 'Yes', false: 'No' } } };
    const classified = await ai.getClassifierApiProvider('typesafe-system-one')
      .classify(typesafe, { state: { text: 'Ship it.' }, questions }, { apiKey: 'ts-key' });
    ai.registerClassifierApiProvider({ api: 'ext-classifier', classify: async (model) => ({ provider: model.provider, answers: {} }) });
    const env = { OSC7577_TOKEN: 'tok', KEEP: '1' };
    const sender = { token: 't', pid: 1, time: 2 };
    pi.appendEntry('exports', {
      cacheWarming: [ai.CACHE_WARMING_MAX_AGE_MS, ai.CACHE_WARMING_MAX_IDLE_AGE_MS, ai.CACHE_WARMING_MINIMUM_EXPECTED_SAVINGS,
        ai.CACHE_WARMING_IDLE_CONTINUATION_PROBABILITY, ai.getCacheWarmingDelayMs(300000), ai.getCacheWarmingDelayMs(5000) ?? null,
        ai.getPromptCacheTtlMs({ promptCache: { short: 300 } }, { cacheRetention: 'short' }),
        ai.getPromptCacheTtlMs({ promptCache: { short: 300 } }, { cacheRetention: 'none' }) ?? null,
        ai.isCacheWarmingReplayable({ api: 'anthropic-messages' }, { reasoning: 'high' }),
        ai.isCacheWarmingReplayable({ api: 'openai-completions' }, { reasoning: 'high' }),
        decision('streaming'), decision('idle'), main.evaluateCacheWarming === ai.evaluateCacheWarming],
      requestOptions: ai.getCacheWarmingRequestOptions({ maxTokens: 9, temperature: 1 }, undefined),
      classifiers: ['typesafe-system-one', 'cloudflare-workers-ai-system-one', 'llama-cpp-classify', 'openai-decisions',
        'pi-decision'].map((api) => typeof ai.getClassifierApiProvider(api)?.classify),
      classified: [classified.provider, classified.stopReason, classified.answers.approved],
      mismatch: thrown(() => ai.getClassifierApiProvider('openai-decisions').classify(typesafe, {}, {})),
      registered: await ai.getClassifierApiProvider('ext-classifier').classify({ api: 'ext-classifier', provider: 'x' }, {}),
      reregister: typeof ai.registerBuiltInClassifierApiProviders,
      headers: [mergeHeaders({ A: '1', B: '2' }, { a: '3' }), mergeHeaders() ?? null, ai.mergeHeaders === mergeHeaders],
      bedrock: thrown(() => ai.setBedrockProviderLoader(() => {})),
      keys: [tui.decodePrintableKey('\x1b[97u'), tui.decodePrintableKey('\x1b[97:65;2u'),
        tui.decodePrintableKey('\x1b[97;5u') ?? null],
      resume: [tui.takeProgramResumeToken(env), Object.keys(env), tui.takeProgramResumeToken({}) ?? null,
        tui.formatProgramResume({ argv: ['pi', '--resume'], cwd: '/w' }, sender),
        tui.formatProgramResume({ argv: ['bin/pi'] }, sender) ?? null, tui.formatProgramResumeClear(sender),
        typeof legacyTui.formatProgramResumeClear],
    });
  }});
}
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn extensions_import_upstream_cache_warming_classifier_and_resume_exports() {
    let classified = json!({"answers": {"approved": {"type": "noul", "noul": 0.95}}});
    let (base, requests) = json_server(vec![classified]).await;
    let files = vec![("exports.ts", EXPORTS.replace("__BASE__", &base))];
    let h = harness(Setup { files, load: vec!["exports.ts"], ..Setup::default() }).await;
    assert!(h.errors().is_empty(), "{:?}", h.errors());
    let prompt = h.session.prompt("/exports", Vec::new());
    tokio::time::timeout(std::time::Duration::from_secs(20), prompt).await.unwrap().unwrap();
    assert!(h.errors().is_empty(), "{:?}", h.errors());
    let entry = h.entries().into_iter().find(|entry| entry["customType"] == "exports").expect("exports entry");
    let data = &entry["data"];
    assert_eq!(
        data["cacheWarming"],
        json!([3_600_000, 1_800_000, 0.05, 0.15, 270_000, null, 300_000, null, false, true, "warm", "stop", true]),
        "{data}"
    );
    assert_eq!(
        data["requestOptions"],
        json!({"maxTokens": 1, "temperature": 1, "disableContinuation": true, "maxRetries": 0})
    );
    assert_eq!(data["classifiers"], json!(["function", "function", "function", "function", "undefined"]));
    assert_eq!(data["classified"], json!(["typesafe", "stop", {"type": "bool", "probability": 0.95}]), "{data}");
    let requests = requests.lock().unwrap().clone();
    assert_eq!(
        (&requests[0]["path"], &requests[0]["authorization"]),
        (&json!("/v1/systemone"), &json!("bearer ts-key"))
    );
    assert_eq!(data["mismatch"], "Mismatched api: typesafe-system-one expected openai-decisions");
    assert_eq!(data["registered"], json!({"provider": "x", "answers": {}}));
    assert_eq!(data["reregister"], "function");
    assert_eq!(data["headers"], json!([{"B": "2", "a": "3"}, null, true]));
    assert_eq!(data["bedrock"], "ERR_PI_UNSUPPORTED: setBedrockProviderLoader is not supported in pi-rust");
    assert_eq!(data["keys"], json!(["a", "A", null]));
    let report = "\x1b]7577;pid=1:time=2:argv=cGk=,LS1yZXN1bWU=:cwd=L3c=\
        :mac=be7c0028de3ccc6c865b10d22b88522329a45183cb529d867ecfac285be6dd82\x1b\\";
    let clear =
        "\x1b]7577;pid=1:time=2:clear=1:mac=3a4cf208e395d2267280938db07e67524114524d0dfb64555de9a3fbbaf7d193\x1b\\";
    assert_eq!(data["resume"], json!(["tok", ["KEEP"], null, report, null, clear, "function"]), "{data}");
}
