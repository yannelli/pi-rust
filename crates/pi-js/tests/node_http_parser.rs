//! The llhttp parser under node:http: the _http_common binding, malformed and lenient
//! (insecureHTTPParser) requests and responses, server headers and request timeouts, and the pool
//! of idle parsers. Each fixture is an async function body; its `.json` file is what Node 22
//! returns for it. Everything stays on localhost.

use crate::common;

use common::*;

async fn check(script: &str, expected: &str) {
    let (_dir, root) = tempdir();
    let (runtime, capture) = runtime(&root);
    let actual = run_cjs_within(&runtime, &root, script, 120).await;
    assert_same_keys(&actual, &serde_json::from_str(expected).unwrap());
    let uncaught = capture.uncaught.lock().unwrap();
    assert!(
        uncaught.is_empty(),
        "{:?}",
        uncaught.iter().map(|(_, error)| error.display_with_stack()).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn http_parser_binding_matches_node() {
    check(include_str!("fixtures/node_http/parser_binding.js"), include_str!("fixtures/node_http/parser_binding.json"))
        .await;
}

#[tokio::test]
async fn http_malformed_requests_match_node() {
    check(
        include_str!("fixtures/node_http/parser_requests.js"),
        include_str!("fixtures/node_http/parser_requests.json"),
    )
    .await;
}

#[tokio::test]
async fn http_malformed_responses_match_node() {
    check(
        include_str!("fixtures/node_http/parser_responses.js"),
        include_str!("fixtures/node_http/parser_responses.json"),
    )
    .await;
}

#[tokio::test]
async fn http_server_timeouts_match_node() {
    check(
        include_str!("fixtures/node_http/parser_timeouts.js"),
        include_str!("fixtures/node_http/parser_timeouts.json"),
    )
    .await;
}

#[tokio::test]
async fn http_parser_pool_matches_node() {
    check(include_str!("fixtures/node_http/parser_pool.js"), include_str!("fixtures/node_http/parser_pool.json")).await;
}
