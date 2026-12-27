//! Node 22.22.2 subprocess results for beforeExit and rejection handling.
use super::Case;

const INVALID_DNS_ORDER: &str = "<internal source line>\n\nTypeError [ERR_INVALID_ARG_VALUE]: The argument '--dns-result-order' must be one of: 'verbatim', 'ipv4first', 'ipv6first'. Received 'bad'\n    at <frames> {\n  code: 'ERR_INVALID_ARG_VALUE'\n}\n\nNode.js v22.22.2\n";

pub(super) const CASES: &[Case] = &[
    Case {
        args: &[
            "-e",
            r#"
const {Worker} = require("worker_threads");
for (const execArgv of [["--dns-result-order"], ["--unhandled_rejections="],
  ["--dns_result_order", "--unhandled-rejections=none"], ["--unhandled_rejections=bad"]]) {
  try { new Worker("void 0", {eval: true, execArgv}); }
  catch (e) { console.log(e.code, e.message); }
}
"#,
        ],
        stdout: "ERR_WORKER_INVALID_EXEC_ARGV Initiated Worker with invalid execArgv flags: --dns-result-order requires an argument\n\
                 ERR_WORKER_INVALID_EXEC_ARGV Initiated Worker with invalid execArgv flags: --unhandled_rejections= requires an argument\n\
                 ERR_WORKER_INVALID_EXEC_ARGV Initiated Worker with invalid execArgv flags: --dns_result_order requires an argument\n\
                 ERR_WORKER_INVALID_EXEC_ARGV Initiated Worker with invalid execArgv flags: invalid value for --unhandled-rejections\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--dns_result_order=ipv6first",
            "--unhandled_rejections=none",
            "-e",
            r#"
const {Worker} = require("node:worker_threads");
(async () => {
  for (const execArgv of [undefined, [], ["--dns-result-order", "ipv4first", "--unhandled_rejections=none"]]) {
    const worker = new Worker(`
      require("node:worker_threads").parentPort.postMessage(require("dns").getDefaultResultOrder());
      Promise.reject(Error("bad"));
    `, {eval:true, execArgv});
    worker.on("message", order => console.log(order));
    worker.on("error", e => console.log(e.message));
    console.log(await new Promise(resolve => worker.once("exit", resolve)));
  }
})();
"#,
        ],
        stdout: "ipv6first\n0\nverbatim\nbad\n1\nipv4first\n0\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "-e",
            r#"require("dns").lookup("localhost", {family: 4}, () => setImmediate(() => process.exit(9)).unref());"#,
        ],
        stdout: "",
        stderr: "",
        code: 9,
    },
    Case {
        args: &[
            "-e",
            r#"require("dns/promises").lookup("localhost", {family: 4}).then(() => setImmediate(() => process.exit(9)).unref());"#,
        ],
        stdout: "",
        stderr: "",
        code: 9,
    },
    Case { args: &["-e", "setImmediate(() => process.exit(5)).unref();"], stdout: "", stderr: "", code: 0 },
    Case {
        args: &[
            "-e",
            r#"console.log(setTimeout(()=>{}, 0).unref()._idleTimeout, setInterval(()=>{}, .5).unref()._idleTimeout);"#,
        ],
        stdout: "1 1\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "-e",
            r#"const { port1, port2 } = new MessageChannel();
port1.on("message", () => console.log("message"));
port1.unref();
port2.unref();
process.once("beforeExit", () => {
  port2.postMessage("x");
  setImmediate(() => console.log("immediate"));
});"#,
        ],
        stdout: "message\nimmediate\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "-e",
            r#"const a = new MessageChannel(), b = new MessageChannel();
a.port1.on("message", () => {
  a.port1.unref();
  console.log("a");
  setImmediate(() => console.log("check")).unref();
});
b.port1.on("message", () => console.log("b"));
b.port1.unref();
a.port2.postMessage(1);
b.port2.postMessage(2);"#,
        ],
        stdout: "a\nb\ncheck\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "-e",
            r#"const {port1,port2}=new (require("worker_threads").MessageChannel)();
port1.on("message",()=>process.exit(9));
port1.unref();
port2.unref();
process.once("beforeExit",()=>port2.postMessage("x"));"#,
        ],
        stdout: "",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "-e",
            r#"const {port1,port2}=new (require("worker_threads").MessageChannel)();
port1.on("message",()=>process.exit(9));
port1.unref();
port2.unref();
process.once("beforeExit",()=>{port2.postMessage("x");process.nextTick(()=>port1.ref())});"#,
        ],
        stdout: "",
        stderr: "",
        code: 9,
    },
    Case {
        args: &[
            "-e",
            r#"const a=setImmediate(()=>{console.log("a", a.hasRef(), b.hasRef()); clearImmediate(b);console.log("b", b.hasRef(),b.ref().hasRef());setImmediate(()=>console.log("later",a.hasRef()))});
const b=setImmediate(()=>console.log("unexpected"));
console.log(a.hasRef(),a.unref().hasRef(),a.ref().hasRef(),b.unref().hasRef());"#,
        ],
        stdout: "true false true false\na false false\nb false false\nlater false\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "-e",
            r#"const t=setTimeout(()=>console.log("timer"),0).unref();process.once("beforeExit",()=>{console.log("woke");t.ref()})"#,
        ],
        stdout: "woke\ntimer\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "-e",
            r#"process.once("beforeExit",()=>{const im=setImmediate(()=>console.log("unref"));im.unref();process.nextTick(()=>im.ref())})"#,
        ],
        stdout: "unref\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "-e",
            r#"process.once("beforeExit",()=>{setTimeout(()=>process.exit(9),0).unref();setImmediate(()=>process.exit(8)).unref()})"#,
        ],
        stdout: "",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["-e", r#"require("timers/promises").setImmediate(2,{ref:false}).then(()=>process.exit(9))"#],
        stdout: "",
        stderr: "",
        code: 0,
    },
    Case { args: &["-e", r#"setTimeout(() => process.exit(9), 0).unref();"#], stdout: "", stderr: "", code: 0 },
    Case {
        args: &["-e", r#"process.once("beforeExit", () => setTimeout(() => process.exit(9), 0).unref());"#],
        stdout: "",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "-e",
            r#"let b;
const a = Promise.reject("a");
process.once("unhandledRejection", () => setImmediate(() => {
  a.catch(() => {});
  b = Promise.reject("b");
}));
process.once("rejectionHandled", () => b.catch(() => {}));
process.on("beforeExit", () => console.log("done"));"#,
        ],
        stdout: "done\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "-e",
            r#"const a=Promise.reject("a"),b=Promise.reject("b");
process.on("unhandledRejection", reason => {
  console.log("unhandled", reason);
  if (reason === "a") b.catch(() => {});
});
process.on("rejectionHandled", q => console.log("handled", q === b));"#,
        ],
        stdout: "unhandled a\nunhandled b\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "-e",
            r#"const a=Promise.reject("a"),b=Promise.reject("b");
process.on("unhandledRejection", reason=>console.log("reject",reason));
process.on("rejectionHandled", q => {
  console.log("handled", q === a ? "a" : "b");
  if(q===a) b.catch(()=>{});
});
setImmediate(()=>{a.catch(()=>{});Promise.reject("c")});"#,
        ],
        stdout: "reject a\nreject b\nhandled a\nhandled b\nreject c\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "-e",
            r#"const a=Promise.reject("a");
process.on("unhandledRejection", (reason, p)=> {
  console.log("reject",reason);p.catch(()=>console.log("catch"));
});
process.on("rejectionHandled", ()=>console.log("handled"));"#,
        ],
        stdout: "reject a\ncatch\nhandled\n",
        stderr: "",
        code: 0,
    },
    // Node with --expose-gc. QuickJS releases these acyclic objects by reference count.
    Case {
        args: &[
            "-e",
            r#"const refs = [];
const kept = new WeakMap();
for (const make of [() => ({}), () => Symbol("error"), () => new Error("error")]) {
  (() => {
    const error = make();
    refs.push(new WeakRef(error));
    kept.set(error, true);
    try { throw error; } catch {}
    refs.push(new WeakRef(error));
  })();
}
setImmediate(() => {
  globalThis.gc?.();
  console.log(refs.map(ref => ref.deref() === undefined).join(" "));
});"#,
        ],
        stdout: "true true true true true true\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["-e", "throw 7"],
        stdout: "",
        stderr: "\n[eval]:1\nthrow 7\n^\n7\n(Use `node --trace-uncaught ...` to show where the exception was thrown)\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &[
            "-e",
            r#"const x = Object.assign(new TypeError("plain"), {code: "ERR_INVALID_ARG_VALUE"});
console.log(require("util").inspect(x).split("\n")[0]);"#,
        ],
        stdout: "TypeError: plain\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "-e",
            "let n=0; process.on('beforeExit', c=>{console.log('before',c); if(++n<3) setImmediate(()=>process.exitCode=n)});process.on('exit',c=>console.log('exit',c))",
        ],
        stdout: "before 0\nbefore 1\nbefore 2\nexit 2\n",
        stderr: "",
        code: 2,
    },
    Case {
        args: &["--dns-result-order=ipv6first", "-p", "require('dns').getDefaultResultOrder()"],
        stdout: "ipv6first\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["--dns_result_order", "ipv4first", "-p", "require('dns/promises').getDefaultResultOrder()"],
        stdout: "ipv4first\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["--unhandled-rejections=bad", "-e", "0"],
        stdout: "",
        stderr: "{exe}: invalid value for --unhandled-rejections\n",
        code: 9,
    },
    Case {
        args: &[
            "-e",
            "const p=Promise.reject('r');process.on('unhandledRejection',(reason,q)=>{console.log('reject',q===p);setImmediate(()=>{p.catch(()=>console.log('catch'));Promise.reject('next').catch(()=>{});process.nextTick(()=>console.log('tick'))})});process.on('rejectionHandled',q=>console.log('handled',q===p))",
        ],
        stdout: "reject true\ntick\ncatch\nhandled true\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--no-warnings",
            "-e",
            "process.on('warning',w=>console.log(w.name,w.id,w.message));process.on('unhandledRejection',()=>{});Promise.reject(0).catch(()=>{});const p=Promise.reject(1);setImmediate(()=>p.catch(()=>{}))",
        ],
        stdout: "PromiseRejectionHandledWarning 2 Promise rejection was handled asynchronously (rejection id: 2)\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--unhandled-rejections=none",
            "--no-warnings",
            "-e",
            "process.on('warning', w=>console.log(w.name));process.on('uncaughtException',(e,o)=>console.log('caught',e.code,o));process.on('unhandledRejection',r=>console.log('unhandled',r));Promise.reject('bad')",
        ],
        stdout: "unhandled bad\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--unhandled-rejections=throw",
            "--no-warnings",
            "-e",
            "process.on('warning', w=>console.log(w.name));process.on('uncaughtException',(e,o)=>console.log('caught',e.code,o));process.on('unhandledRejection',r=>console.log('unhandled',r));Promise.reject('bad')",
        ],
        stdout: "unhandled bad\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--unhandled-rejections=strict",
            "--no-warnings",
            "-e",
            "process.on('warning', w=>console.log(w.name));process.on('uncaughtException',(e,o)=>console.log('caught',e.code,o));process.on('unhandledRejection',r=>console.log('unhandled',r));Promise.reject('bad')",
        ],
        stdout: "caught ERR_UNHANDLED_REJECTION unhandledRejection\nunhandled bad\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--unhandled-rejections=warn",
            "--no-warnings",
            "-e",
            "process.on('warning', w=>console.log(w.name));process.on('uncaughtException',(e,o)=>console.log('caught',e.code,o));process.on('unhandledRejection',r=>console.log('unhandled',r));Promise.reject('bad')",
        ],
        stdout: "unhandled bad\nUnhandledPromiseRejectionWarning\nUnhandledPromiseRejectionWarning\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--unhandled-rejections=warn-with-error-code",
            "--no-warnings",
            "-e",
            "process.on('warning', w=>console.log(w.name));process.on('uncaughtException',(e,o)=>console.log('caught',e.code,o));process.on('unhandledRejection',r=>console.log('unhandled',r));Promise.reject('bad')",
        ],
        stdout: "unhandled bad\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--no-warnings",
            "--unhandled-rejections=warn-with-error-code",
            "-e",
            "process.on('warning', w=>console.log(w.name)); Promise.reject('bad')",
        ],
        stdout: "UnhandledPromiseRejectionWarning\nUnhandledPromiseRejectionWarning\n",
        stderr: "",
        code: 1,
    },
    Case { args: &["--unhandled-rejections=none", "-e", "Promise.reject('bad')"], stdout: "", stderr: "", code: 0 },
    Case {
        args: &[
            "-e",
            "process.on('uncaughtException', (e,o)=>console.log(o,e.message));process.on('unhandledRejection',()=>console.log('rejected'));require('dns').lookup('localhost',()=>{throw Error('dns')})",
        ],
        stdout: "uncaughtException dns\n",
        stderr: "",
        code: 0,
    },
    Case { args: &["--dns-result-order=bad", "-e", "0"], stdout: "", stderr: INVALID_DNS_ORDER, code: 1 },
    Case {
        args: &[
            "-e",
            r#"
const { Worker } = require("worker_threads");
const w = new Worker("throw Error(1)", { eval: true, execArgv: ["--dns-result-order=bad"], stderr: true });
w.stderr.on("data", b => console.log("worker-stderr", b.toString()));
for (const ev of ["online", "exit", "error"]) w.on(ev, x => console.log(ev, x));
"#,
        ],
        stdout: "exit 1\n",
        stderr: INVALID_DNS_ORDER,
        code: 0,
    },
    Case {
        args: &[
            "-e",
            r#"
const { Worker } = require("worker_threads");
const w = new Worker(`
  const child = new (require("worker_threads").Worker)("0", {
    eval: true, stderr: true, execArgv: ["--dns-result-order=bad"]
  });
  child.stderr.on("data", () => console.log("inner-captured"));
  child.on("exit", code => console.log("inner", code));
`, { eval: true, stderr: true });
w.stderr.on("data", () => console.log("outer-captured"));
w.on("exit", code => console.log("outer", code));
"#,
        ],
        stdout: "inner 1\nouter 0\n",
        stderr: INVALID_DNS_ORDER,
        code: 0,
    },
];
