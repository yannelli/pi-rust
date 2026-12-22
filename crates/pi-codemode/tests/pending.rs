//! Calls of pending namespaces' tools (the executor part of upstream `codemode/execute.ts`): a call waits for its
//! namespace, then runs the tool or fails saying why, and lookups wait for the pending namespaces they name.

use crate::support;

use std::sync::Arc;
use std::time::Duration;

use pi_codemode::{
    CodemodeNestedCallStatus, CodemodeToolInfo, CodemodeToolOptions, PendingNamespace, PendingReady, ToolNamespace,
    execute_codemode,
};
use serde_json::json;
use support::*;
use tokio_util::sync::CancellationToken;

fn pending(name: &str) -> (pi_codemode::PendingSettle, PendingNamespace) {
    let (settle, ready) = PendingReady::new();
    (settle, PendingNamespace { namespace: ToolNamespace::new(name), ready })
}

fn tool(name: &str) -> CodemodeToolInfo {
    CodemodeToolInfo::new(name, "A tool.", json!({ "type": "object", "properties": {} }))
}

#[tokio::test]
async fn fails_a_call_to_a_ready_namespace_without_the_tool() {
    let (settle, lab) = pending("lab");
    settle.settle(Ok(()));
    let host = Arc::new(FakeHost::default().with_pending(lab));
    let output = run_script(&host, "return await tools.lab.run({});").await;
    assert!(output.is_error);
    assert!(result_text(&output).contains(r#"Tool "lab__run" is not available: lab has no tools"#));
    let row = &output.details.calls[0];
    assert_eq!((row.name.as_str(), row.status), ("lab__run", CodemodeNestedCallStatus::Error));

    let (settle, lab) = pending("lab");
    settle.settle(Ok(()));
    let mut host = FakeHost::default().with_pending(lab);
    for index in 1..=11 {
        host = host.tool(tool(&format!("lab__t{index}")), |_| text_outcome("ran"));
    }
    let output = run_script(&Arc::new(host), "return await tools.lab.run({});").await;
    assert!(result_text(&output).contains(
        r#"Tool "lab__run" is not available: lab has no such tool. Its tools: lab__t1, lab__t2, lab__t3, lab__t4, lab__t5, lab__t6, lab__t7, lab__t8, lab__t9, lab__t10, ..."#
    ));
}

#[tokio::test]
async fn an_aborted_script_stops_waiting_and_cancels_the_call() {
    let (_settle, lab) = pending("lab");
    let host: Arc<dyn pi_codemode::CodemodeHost> = Arc::new(FakeHost::default().with_pending(lab));
    let cancel = CancellationToken::new();
    let abort = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        abort.cancel();
    });
    let options = CodemodeToolOptions::default();
    let output =
        execute_codemode(host, "call-1", "return await tools.lab.run({});", cancel, None, &options).await.unwrap();
    assert!(output.is_error);
    assert_eq!(output.details.calls[0].status, CodemodeNestedCallStatus::Cancelled);
}

#[tokio::test]
async fn a_lookup_waits_for_the_pending_namespace_it_names_and_a_search_does_not() {
    let (settle, lab) = pending("lab");
    let host = Arc::new(FakeHost::default().with_pending(lab).tool(tool("other"), |_| text_outcome("")));
    let output = run_script(&host, r#"return await api({ query: "anything" });"#).await;
    assert!(result_text(&output).contains("// not searched, still connecting: lab;"), "{}", result_text(&output));

    let waiting = tokio::spawn({
        let host = host.clone();
        async move { run_script(&host, r#"return await api("lab");"#).await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!waiting.is_finished());
    settle.settle(Ok(()));
    let output = waiting.await.unwrap();
    assert!(!output.is_error, "{}", result_text(&output));
}
