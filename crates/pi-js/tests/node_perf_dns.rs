//! Callback and promise lookups finish before their DNS performance entries.

use crate::common::*;
use serde_json::json;

#[tokio::test]
async fn dns_performance_entries_match_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const dns = require("dns");
const { PerformanceObserver } = require("perf_hooks");
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
const log = [];
let resume;
const observer = new PerformanceObserver((list) => {
  for (const { name, detail } of list.getEntries()) {
    if (name === "lookup") {
      log.push([name, detail.hostname, detail.family, detail.order, detail.verbatim, typeof detail.addresses[0]]);
    } else {
      log.push([name, detail.host, detail.port, typeof detail.hostname, typeof detail.service]);
    }
  }
  resume();
});
observer.observe({ type: "dns" });
for (const promises of [false, true]) {
  for (const method of ["lookup", "lookupService"]) {
    const label = (promises ? "promise " : "callback ") + method;
    stage(label);
    const observed = new Promise((resolve) => { resume = resolve; });
    const args = method === "lookup" ? ["localhost", { family: 4, all: promises, order: "ipv4first" }] : ["127.0.0.1", 80];
    if (promises) {
      await dns.promises[method](...args);
      log.push(label);
    } else {
      dns[method](...args, (error) => {
        if (error) throw error;
        log.push(label);
      });
    }
    await observed;
  }
}
observer.disconnect();
return log;
"#,
        20,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(
        actual,
        json!([
            "callback lookup",
            ["lookup", "localhost", 4, "ipv4first", false, "string"],
            "callback lookupService",
            ["lookupService", "127.0.0.1", 80, "string", "string"],
            "promise lookup",
            ["lookup", "localhost", 4, "ipv4first", false, "object"],
            "promise lookupService",
            ["lookupService", "127.0.0.1", 80, "string", "string"]
        ])
    );
}
