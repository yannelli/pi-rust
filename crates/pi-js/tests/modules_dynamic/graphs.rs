//! Concurrent dynamic roots and a require created by an ES module.

use crate::common::{run_cjs_within, runtime, tempdir, write};
use serde_json::json;

#[tokio::test]
async fn create_require_observes_each_pending_graph() {
    let (_dir, root) = tempdir();
    write(&root, "first.mjs", "export {value} from './left.mjs';");
    write(&root, "second.mjs", "export {value} from './right.mjs';");
    write(&root, "left.mjs", "export const value = 1;");
    write(&root, "right.mjs", "export const value = 2;");
    write(&root, "independent.mjs", "export const value = 3;");
    write(&root, "broken.mjs", "import './missing.mjs';");
    write(
        &root,
        "parallel.mjs",
        r#"
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const out = [];
const get = name => {
  try { return require(name).value; }
  catch (e) { return e.code; }
};
stage("start imports");
const first = import("./first.mjs"), second = import("./second.mjs");
const missing = () => import("./broken.mjs").catch(e => e);
const bad = missing();
for (let n = 0; n < 3; n++) await 0;
stage("require dependencies");
out.push(get("./left.mjs"), get("./right.mjs"), get("./independent.mjs"));
const again = missing();
stage("await graphs");
const [a, b, e1, e2] = await Promise.all([first, second, bad, again]);
out.push(a.value, b.value, e1.code, e1 === e2);
out.push(get("./left.mjs"), get("./right.mjs"));
export {out};
"#,
    );
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
globalThis.stage = name => require("fs").appendFileSync(require("path").join(__dirname, "stage"), name + "\n");
stage("load entry");
return (await import("./parallel.mjs")).out;
"#,
        20,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(
        actual,
        json!(["ERR_INTERNAL_ASSERTION", "ERR_INTERNAL_ASSERTION", 3, 1, 2, "ERR_MODULE_NOT_FOUND", true, 1, 2])
    );
}
