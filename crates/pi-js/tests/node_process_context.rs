//! Node 22.22.2 subprocess results for rejection stores and domains.
use super::Case;

pub(super) const CASES: &[Case] = &[
    // Warm Node's rejection handler first. Unwind one spread call before rejecting.
    Case {
        args: &[
            "-e",
            r#"
Promise.reject(0).catch(() => {});
require("async_hooks");
let reject;
new Promise((_, fail) => reject = fail);
process.on("unhandledRejection", reason => console.log(reason));
const args = Array(1024).fill(0);
(function recurse() {
  let overflow;
  try { overflow = recurse(...args); } catch { return true; }
  if (overflow) reject("original");
})();
"#,
        ],
        stdout: "original\n",
        stderr: "",
        code: 0,
    },
    // Node with --expose-gc. Keep both promises live through the collection.
    Case {
        args: &[
            "-e",
            r#"
const als = new (require("async_hooks").AsyncLocalStorage)();
const refs = [], promises = [];
process.on("unhandledRejection", () => {});
process.on("rejectionHandled", () => als.enterWith("stale"));
for (let i = 0; i < 2; i++) {
  let reject;
  const p = new Promise((_, r) => reject = r);
  promises.push(p);
  const store = {i};
  refs.push(new WeakRef(store));
  als.run(store, () => reject(i));
  if (!i) p.catch(() => {});
}
setImmediate(() => promises[1].catch(() => {}));
setImmediate(() => {
  globalThis.gc?.();
  console.log(als.getStore(), promises.length, refs.map(ref => !!ref.deref()).join(" "));
});
"#,
        ],
        stdout: "undefined 2 false false\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "-e",
            r#"
const {AsyncLocalStorage} = require("async_hooks");
const a = new AsyncLocalStorage();
const domain = require("domain"), d = domain.create(), e = domain.create();
function log(where, reason) {
  console.log(where, reason, a.getStore(), process.domain === d ? "d" : process.domain === e ? "e" : "none");
}
process.on("unhandledRejection", r => log("process", r));
d.on("error", r => log("d", r));
e.on("error", r => log("e", r));
let reject1, reject2, reject3;
a.run("creation", () => d.run(() => {
  new Promise((_, fail) => reject1 = fail);
  new Promise((_, fail) => reject2 = fail);
  Promise.resolve().then(() => { throw "chain"; });
  (async () => { await 0; throw "async"; })();
  Promise.resolve({then(_, reject) { reject("thenable"); }});
  Promise.reject("pass").then();
}));
a.run("outer", () => new Promise((_, fail) => reject3 = fail));
reject1("outside");
e.run(() => reject2("other"));
d.run(() => reject3("entered"));
a.run("another", () => Promise.reject("simple"));
"#,
        ],
        stdout: "process outside creation none\ne other creation none\nd entered outer none\nprocess simple another none\n\
                 d chain creation none\nd async creation none\nd thenable creation none\nd pass creation none\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "-e",
            r#"
const {AsyncLocalStorage}=require("node:async_hooks");
const a=new AsyncLocalStorage(),d=require("domain").create();
process.on("unhandledRejection",e=>console.log("unhandled",e.message,a.getStore()));
process.on("rejectionHandled",()=>console.log("handled",a.getStore()));
d.on("error",e=>console.log("domain",e.message,a.getStore()));
let reject;
const p=a.run("create",()=>new Promise((_,r)=>reject=r));
a.run("reject",()=>reject(Error("separate")));
a.run("simple",()=>Promise.reject(Error("simple")));
a.run("inside",()=>d.run(()=>Promise.reject(Error("domain"))));
a.run("late",()=>setImmediate(()=>p.catch(()=>{})));
"#,
        ],
        stdout: "unhandled separate create\nunhandled simple simple\ndomain domain inside\nhandled undefined\n",
        stderr: "",
        code: 0,
    },
];
