//! `--insecure-http-parser` and `--max-http-header-size` on the command line and in NODE_OPTIONS.
//! Node reads them at startup, so each case runs in a child that runs this test binary like `node`.
//! Everything stays on localhost.

mod common;

use common::*;

/// Parses one request and one response that only lenient parsing accepts, with the process's
/// settings and the per-server and per-request options named by argv[2].
const CHILD: &str = r#"
const http = require("http");
const net = require("net");
const option = { flag: undefined, strict: false, lenient: true }[process.argv[2]];
const out = { maxHeaderSize: http.maxHeaderSize, warnings: [] };
process.on("warning", (warning) => out.warnings.push([warning.name, warning.message]));
const listen = (server) => new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(server.address().port)));
(async () => {
  const server = http.createServer({ insecureHTTPParser: option }, (req, res) => {
    out.server = ["request", req.headers.x];
    res.end("ok");
  });
  server.on("clientError", (error, socket) => {
    out.server = ["clientError", error.code];
    socket.destroy();
  });
  const port = await listen(server);
  await new Promise((resolve) => {
    const socket = net.connect(port, "127.0.0.1", () => socket.write("GET / HTTP/1.1\r\nHost: x\r\nX: a\x01b\r\nConnection: close\r\n\r\n"));
    socket.resume();
    socket.on("close", resolve);
  });
  server.close();
  const raw = net.createServer((socket) => socket.once("data", () => socket.end("HTTP/1.1 200 OK\r\nX: a\x00b\r\nContent-Length: 0\r\n\r\n")));
  const rawPort = await listen(raw);
  await new Promise((resolve) => {
    const req = http.get({ port: rawPort, host: "127.0.0.1", agent: false, insecureHTTPParser: option }, (res) => {
      out.client = ["response", res.headers.x];
      res.resume();
      res.on("end", resolve);
    });
    req.on("error", (error) => {
      out.client = ["error", error.code];
      resolve();
    });
  });
  raw.close();
  process.stdout.write(JSON.stringify(out));
})();
"#;

/// Runs CHILD with each command line and NODE_OPTIONS and collects what each printed.
const PARENT: &str = r#"
const { execFileSync } = require("child_process");
const path = require("path");
const child = path.join(__dirname, "child.js");
const runs = {
  plain: [[], "", "flag"],
  flag: [["--insecure-http-parser"], "", "flag"],
  flagStrictOption: [["--insecure-http-parser"], "", "strict"],
  lenientOption: [[], "", "lenient"],
  nodeOptions: [[], "--insecure-http-parser --max-http-header-size=1000", "flag"],
  negated: [["--no-insecure-http-parser"], "--insecure-http-parser", "flag"],
  headerSize: [["--max-http-header-size=2048"], "", "flag"],
};
const out = {};
for (const [name, [args, nodeOptions, mode]] of Object.entries(runs)) {
  const env = { ...process.env, NODE_OPTIONS: nodeOptions };
  out[name] = JSON.parse(execFileSync(process.execPath, [...args, child, mode], { env, timeout: 60000, stdio: ["ignore", "pipe", "ignore"] }).toString());
}
return out;
"#;

/// What Node 22 prints for PARENT, with CHILD as child.js.
const EXPECTED: &str = r#"{"plain":{"maxHeaderSize":16384,"warnings":[],"server":["clientError","HPE_INVALID_HEADER_TOKEN"],"client":["error","HPE_INVALID_HEADER_TOKEN"]},"flag":{"maxHeaderSize":16384,"warnings":[["Warning","Using insecure HTTP parsing"]],"server":["request","a\u0001b"],"client":["response","a\u0000b"]},"flagStrictOption":{"maxHeaderSize":16384,"warnings":[],"server":["clientError","HPE_INVALID_HEADER_TOKEN"],"client":["error","HPE_INVALID_HEADER_TOKEN"]},"lenientOption":{"maxHeaderSize":16384,"warnings":[],"server":["request","a\u0001b"],"client":["response","a\u0000b"]},"nodeOptions":{"maxHeaderSize":1000,"warnings":[["Warning","Using insecure HTTP parsing"]],"server":["request","a\u0001b"],"client":["response","a\u0000b"]},"negated":{"maxHeaderSize":16384,"warnings":[],"server":["clientError","HPE_INVALID_HEADER_TOKEN"],"client":["error","HPE_INVALID_HEADER_TOKEN"]},"headerSize":{"maxHeaderSize":2048,"warnings":[],"server":["clientError","HPE_INVALID_HEADER_TOKEN"],"client":["error","HPE_INVALID_HEADER_TOKEN"]}}"#;

/// Set for children, so one that is not asked to run JavaScript cannot rerun the tests.
const GUARD: &str = "PI_JS_HTTP_OPTIONS_CHILD";

fn main() {
    if let Some(code) = pi_js::runner::child_main() {
        std::process::exit(code);
    }
    if std::env::var_os(GUARD).is_some() {
        std::process::exit(97);
    }
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    runtime.block_on(options_cases());
    println!("test http_parser_options_match_node ... ok\n\ntest result: ok. 1 passed; 0 failed");
}

async fn options_cases() {
    let (_dir, root) = tempdir();
    let capture = std::sync::Arc::new(Capture::default());
    let mut options = options(&root, &capture);
    let mut env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
    env.insert(GUARD.into(), "1".into());
    options.env = Some(env);
    let runtime = pi_js::JsRuntime::new(options).unwrap();
    write(&root, "child.js", CHILD);
    let actual = run_cjs_within(&runtime, &root, PARENT, 240).await;
    println!("{actual}");
    assert_same_keys(&actual, &serde_json::from_str(EXPECTED).unwrap());
}
