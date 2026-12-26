//! Uncaught errors and option values in the `node` command line (the `PI_JS_FORK` runner of
//! child_process.fork) against Node 22.22.2: stdout, stderr and the exit code of each run. The expected
//! stderr is
//! Node's, with each run of stack frames written as one `    at <frames>` line, because V8 and
//! QuickJS name and place frames differently and Node's own frames are not this runtime's, and
//! with `<internal source line>` for the source line Node prints from its own modules. The last
//! line names the runtime's Node version, and the --trace-uncaught hint and the errors for options
//! name argv[0], which is this test binary. TOP_FRAMES compares the top frame where the loader
//! moves positions.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

#[path = "node_process_fatal_fixtures.rs"]
mod fixtures;
use fixtures::FIXTURES;
#[path = "node_process_context.rs"]
mod context;
#[path = "node_process_input.rs"]
mod input;
#[path = "node_process_options.rs"]
mod options;

struct Case {
    args: &'static [&'static str],
    stdout: &'static str,
    stderr: &'static str,
    code: i32,
}

const CASES: &[Case] = &[
    Case {
        args: &["async_fn.js"],
        stdout: "",
        stderr: "{dir}async_fn.js:3\n  throw new Error('async');\n        ^\n\nError: async\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case { args: &["capture_sync.js"], stdout: "capture main\nexit 0\n", stderr: "", code: 0 },
    Case {
        args: &["capture_throws.js"],
        stdout: "",
        stderr: "{dir}capture_throws.js:2\nprocess.setUncaughtExceptionCaptureCallback(() => { throw new Error('from capture'); });\n                                                    ^\n\nError: from capture\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 7,
    },
    Case {
        args: &["custom_inspect.js"],
        stdout: "",
        stderr: "{dir}custom_inspect.js:3\nthrow error;\n^\n\nError: custom\n    at <frames> {\n  [Symbol(nodejs.util.inspect.custom)]: [Function (anonymous)]\n}\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["error_props.js"],
        stdout: "",
        stderr: "{dir}error_props.js:4\nthrow error;\n^\n\nTypeError: bad thing\n    at <frames> {\n  code: 'E_BAD',\n  extra: { n: 1 }\n}\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case { args: &["esm_capture.mjs"], stdout: "capture esm cap\n", stderr: "", code: 0 },
    Case { args: &["esm_fatal.mjs"], stdout: "listener esm unhandledRejection\n", stderr: "", code: 0 },
    Case {
        args: &["esm_num.mjs"],
        stdout: "",
        stderr: "\n<internal source line>\n42\n(Use `node --trace-uncaught ...` to show where the exception was thrown)\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["esm_plain.mjs"],
        stdout: "exit 1\n",
        stderr: "{url}esm_plain.mjs:2\nthrow new Error('esm plain');\n      ^\n\nError: esm plain\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case { args: &["exit_calls_exit.js"], stdout: "exit 1\n", stderr: "", code: 3 },
    Case {
        args: &["exit_code_rejection.js"],
        stdout: "exit 1 1\n",
        stderr: "{dir}exit_code_rejection.js:3\nPromise.reject(new Error('r'));\n               ^\n\nError: r\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["exit_listener_throws.js"],
        stdout: "",
        stderr: "{dir}exit_listener_throws.js:2\nthrow new Error('main');\n^\n\nError: main\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["exit_sets_code.js"],
        stdout: "exit 1\n",
        stderr: "{dir}exit_sets_code.js:2\nthrow new Error('main');\n^\n\nError: main\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 9,
    },
    Case {
        args: &["fake_error.js"],
        stdout: "",
        stderr: "\n{dir}fake_error.js:1\nthrow { name: 'Fake', message: 'not an error', stack: 'Fake: not an error\\n    at nowhere' };\n^\n{\n  name: 'Fake',\n  message: 'not an error',\n  stack: 'Fake: not an error\\n    at nowhere'\n}\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["fatal_rejection.js"],
        stdout: "exit 1\n",
        stderr: "<internal source line>\n\nUnhandledPromiseRejection: This error originated either by throwing inside of an async function without a catch block, or by rejecting a promise which was not handled with .catch(). The promise rejected with the reason \"42\".\n    at <frames> {\n  code: 'ERR_UNHANDLED_REJECTION'\n}\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["fatal_rejection_error.js"],
        stdout: "exit 1\n",
        stderr: "{dir}fatal_rejection_error.js:2\nPromise.reject(new Error('rejected'));\n               ^\n\nError: rejected\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["fatal_sync.js"],
        stdout: "exit 1 1\n",
        stderr: "{dir}fatal_sync.js:3\nthrow new Error('main');\n^\n\nError: main\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["fatal_timer.js"],
        stdout: "exit 1\n",
        stderr: "{dir}fatal_timer.js:2\nsetTimeout(() => { throw new Error('late'); }, 1);\n                   ^\n\nError: late\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["finally.js"],
        stdout: "cleanup\n",
        stderr: "{dir}finally.js:2\n  throw new Error('a');\n  ^\n\nError: a\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["handler_throws.js"],
        stdout: "",
        stderr: "{dir}handler_throws.js:2\nprocess.on('uncaughtException', () => { throw new Error('inner'); });\n                                        ^\n\nError: inner\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 7,
    },
    Case {
        args: &["listener_throws_rej.js"],
        stdout: "exit 1\n",
        stderr: "{dir}listener_throws_rej.js:2\nprocess.on('unhandledRejection', () => { throw new Error('from listener'); });\n                                         ^\n\nError: from listener\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["monitor_only.js"],
        stdout: "monitor boom uncaughtException\nexit 1\n",
        stderr: "{dir}monitor_only.js:3\nthrow new Error('boom');\n^\n\nError: boom\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["nested.js"],
        stdout: "",
        stderr: "{dir}nested.js:2\n\tthrow new RangeError('deep');\n\t^\n\nRangeError: deep\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case { args: &["order_micro.js"], stdout: "listener main\ntick\nmicro\nimmediate\n", stderr: "", code: 0 },
    Case { args: &["rejection_handled_listener.js"], stdout: "unhandled 42\nexit 0\n", stderr: "", code: 0 },
    Case {
        args: &["rejection_object.js"],
        stdout: "",
        stderr: "<internal source line>\n\nUnhandledPromiseRejection: This error originated either by throwing inside of an async function without a catch block, or by rejecting a promise which was not handled with .catch(). The promise rejected with the reason \"#<Object>\".\n    at <frames> {\n  code: 'ERR_UNHANDLED_REJECTION'\n}\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["rethrow.js"],
        stdout: "caught\n",
        stderr: "{dir}rethrow.js:5\n  throw error;\n  ^\n\nError: a\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case { args: &["sync_throw.js"], stdout: "listener main uncaughtException\nexit 0\n", stderr: "", code: 0 },
    Case {
        args: &["throw_in_exit_normal.js"],
        stdout: "main done\n",
        stderr: "{dir}throw_in_exit_normal.js:1\nprocess.on('exit', () => { throw new Error('in exit'); });\n                           ^\n\nError: in exit\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["throw_null.js"],
        stdout: "",
        stderr: "\n{dir}throw_null.js:1\nthrow null;\n^\nnull\n(Use `node --trace-uncaught ...` to show where the exception was thrown)\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["throw_object.js"],
        stdout: "",
        stderr: "\n{dir}throw_object.js:1\nthrow { a: 1, b: 'x' };\n^\n{ a: 1, b: 'x' }\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["throw_string.js"],
        stdout: "exit 1\n",
        stderr: "\n{dir}throw_string.js:2\nthrow 'plain string';\n^\nplain string\n(Use `node --trace-uncaught ...` to show where the exception was thrown)\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["throw_symbol.js"],
        stdout: "",
        stderr: "\n{dir}throw_symbol.js:1\nthrow Symbol('s');\n^\n\n(Use `node --trace-uncaught ...` to show where the exception was thrown)\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["-r", "./pre.js", "main_ok.js"],
        stdout: "",
        stderr: "{dir}pre.js:1\nthrow new Error('pre')\n^\n\nError: pre\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case { args: &["-r", "./pre_handled.js", "main_ok.js"], stdout: "listener pre handled\n", stderr: "", code: 0 },
    Case {
        args: &["-e", "process.on('exit', (code) => console.log('exit', code)); throw new Error('evaled')"],
        stdout: "exit 1\n",
        stderr: "[eval]:1\nprocess.on('exit', (code) => console.log('exit', code)); throw new Error('evaled')\n                                                         ^\n\nError: evaled\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["-p", "process.on('exit', () => console.log('first')); 6 * 7"],
        stdout: "first\n42\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["-p", "process.exitCode = 3; ({ a: [1, 'x'] })"],
        stdout: "{ a: [ 1, 'x' ] }\n",
        stderr: "",
        code: 3,
    },
    Case {
        args: &[
            "--import",
            "./imp.mjs",
            "-e",
            "process.on('uncaughtException', (e, origin) => console.log('listener', origin, e.message)); throw new Error('a')",
        ],
        stdout: "listener unhandledRejection a\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["--import", "./imp.mjs", "-e", "throw new Error('b')"],
        stdout: "",
        stderr: "[eval]:1\nthrow new Error('b')\n^\n\nError: b\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--import", "./imp.mjs", "-e", "throw 5"],
        stdout: "",
        stderr: "\n<internal source line>\n5\n(Use `node --trace-uncaught ...` to show where the exception was thrown)\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--import", "./imp.mjs", "import_listener.js"],
        stdout: "listener unhandledRejection\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["--import", "./imp.mjs", "import_throw.js"],
        stdout: "exit 1\n",
        stderr: "{dir}import_throw.js:2\n  throw new Error('c');\n        ^\n\nError: c\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &[
            "--max-http-header-size",
            "16384",
            "-p",
            "JSON.stringify([process.execArgv, process.argv.slice(1)])",
            "a",
        ],
        stdout: "[[\"--max-http-header-size\",\"16384\",\"-p\",\"JSON.stringify([process.execArgv, process.argv.slice(1)])\"],[\"a\"]]\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--title",
            "t",
            "-e",
            "console.log(JSON.stringify(process.argv.slice(1)))",
            "--unhandled-rejections",
            "strict",
            "a",
            "--title",
            "b",
        ],
        stdout: "[\"a\",\"--title\",\"b\"]\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--dns-result-order",
            "ipv4first",
            "--input-type",
            "commonjs",
            "-C",
            "dev",
            "argv.js",
            "x",
            "--title",
            "y",
        ],
        stdout: "[[\"--dns-result-order\",\"ipv4first\",\"--input-type\",\"commonjs\",\"-C\",\"dev\"],[\"x\",\"--title\",\"y\"]]\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["--title", "\\-t", "--max_http_header_size", "1", "-p", "JSON.stringify(process.execArgv)"],
        stdout: "[\"--title\",\"\\\\-t\",\"--max_http_header_size\",\"1\",\"-p\",\"JSON.stringify(process.execArgv)\"]\n",
        stderr: "",
        code: 0,
    },
    Case { args: &["-p", "-e", "6 * 7"], stdout: "42\n", stderr: "", code: 0 },
    Case { args: &["-pe", "6 * 7"], stdout: "42\n", stderr: "", code: 0 },
    Case { args: &["-p", "\\-1"], stdout: "-1\n", stderr: "", code: 0 },
    Case { args: &["-p"], stdout: "undefined\n", stderr: "", code: 0 },
    Case { args: &["--", "argv.js", "--title", "z"], stdout: "[[],[\"--title\",\"z\"]]\n", stderr: "", code: 0 },
    Case { args: &["--title"], stdout: "", stderr: "{exe}: --title requires an argument\n", code: 9 },
    Case { args: &["-r", "-e", "1"], stdout: "", stderr: "{exe}: -r requires an argument\n", code: 9 },
    Case { args: &["--import=", "-e", "1"], stdout: "", stderr: "{exe}: --import= requires an argument\n", code: 9 },
    Case { args: &["-pe"], stdout: "", stderr: "{exe}: --eval requires an argument\n", code: 9 },
    Case {
        args: &["--no-title", "x"],
        stdout: "",
        stderr: "{exe}: --no-title is an invalid negation because it is not a boolean option\n",
        code: 9,
    },
];

/// The top frame Node prints for an uncaught error in a file whose code the loader wraps or
/// transpiles, so that QuickJS places the frame elsewhere in the code it ran.
const TOP_FRAMES: &[(&str, &str)] =
    &[("first_line.js", "    at f ({dir}first_line.js:1:22)"), ("typed.ts", "    at f ({dir}typed.ts:6:9)")];

fn main() {
    if let Some(code) = pi_js::runner::child_main() {
        std::process::exit(code);
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let root = pi_js::resolve::canonical(dir.path());
    for (name, text) in FIXTURES {
        std::fs::write(root.join(name), text).expect("write fixture");
    }
    let exe = std::env::current_exe().expect("test binary");
    let (version, _, _) = run(&exe, &root, &["-p", "process.version"]);
    let mut failures: Vec<String> = Vec::new();
    let file = root.join("stdin");
    std::fs::write(&file, input::STDIN).unwrap();
    let stdin = Stdio::from(std::fs::File::open(&file).unwrap());
    let result = run_with_stdin(&exe, &root, &["--input_type", "module", "-", "value"], stdin);
    assert_eq!(result, ("[eval1] true undefined undefined -:value\n".into(), String::new(), Some(0)));
    std::fs::write(&file, r#"const n: number = 2; console.log(module.id, __filename, __dirname, exports === module.exports, process._eval.includes("n: number"));"#).unwrap();
    let stdin = Stdio::from(std::fs::File::open(file).unwrap());
    let result = run_with_stdin(&exe, &root, &["--input-type=commonjs-typescript", "-"], stdin);
    assert_eq!(result, ("[stdin] [stdin] . true true\n".into(), String::new(), Some(0)));
    for case in CASES.iter().chain(options::CASES).chain(context::CASES).chain(input::CASES) {
        let expected = (case.stdout.to_string(), expand(case.stderr, &root, &exe, version.trim_end()), Some(case.code));
        let (stdout, stderr, code) = run(&exe, &root, case.args);
        let actual = (stdout, collapse_frames(&stderr), code);
        if actual != expected {
            failures.push(format!("{:?}\n  expected: {expected:?}\n  actual:   {actual:?}", case.args));
        }
    }
    for (file, frame) in TOP_FRAMES {
        let expected = expand(frame, &root, &exe, version.trim_end());
        let (_, stderr, _) = run(&exe, &root, &[*file]);
        let actual = stderr.lines().find(|line| line.starts_with("    at ")).unwrap_or_default();
        if actual != expected {
            failures.push(format!("{file} top frame\n  expected: {expected:?}\n  actual:   {actual:?}"));
        }
    }
    if failures.is_empty() {
        println!("test node_process_fatal ... ok\n\ntest result: ok. 1 passed; 0 failed");
    } else {
        eprintln!("test node_process_fatal ... FAILED\n{}", failures.join("\n"));
        std::process::exit(101);
    }
}

/// Run the runner in `cwd`; the stdout, stderr and exit code, or a failure after a minute.
fn run(exe: &Path, cwd: &Path, args: &[&str]) -> (String, String, Option<i32>) {
    run_with_stdin(exe, cwd, args, Stdio::null())
}

fn run_with_stdin(exe: &Path, cwd: &Path, args: &[&str], stdin: Stdio) -> (String, String, Option<i32>) {
    let child = Command::new(exe)
        .args(args)
        .current_dir(cwd)
        .env("PI_JS_FORK", "1")
        .env_remove("FORCE_COLOR")
        .env_remove("NO_COLOR")
        .env_remove("NODE_OPTIONS")
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn the runner");
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(child.wait_with_output());
    });
    match receiver.recv_timeout(Duration::from_secs(60)) {
        Ok(Ok(output)) => (
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
            output.status.code(),
        ),
        Ok(Err(error)) => panic!("{args:?}: {error}"),
        Err(_) => {
            eprintln!("test node_process_fatal ... FAILED: {args:?} did not exit within a minute");
            std::process::exit(101);
        }
    }
}

/// Node's stderr as this runtime prints it: fixture paths and URLs in this directory, the runtime's
/// version, and this binary as argv[0].
fn expand(stderr: &str, root: &Path, exe: &Path, version: &str) -> String {
    let argv0 = exe.file_stem().and_then(|stem| stem.to_str()).expect("test binary name");
    let dir = format!("{}{}", root.display(), std::path::MAIN_SEPARATOR);
    let path = root.display().to_string().replace('\\', "/");
    let url = format!("file://{}{path}/", if path.starts_with('/') { "" } else { "/" });
    stderr
        .replace("{dir}", &dir)
        .replace("{url}", &url)
        .replace("Node.js v22.22.2", &format!("Node.js {version}"))
        .replace("`node --trace-uncaught", &format!("`{argv0} --trace-uncaught"))
        .replace("{exe}", &exe.display().to_string())
}

/// Each run of `    at ` lines as one line, keeping the ` {` of inspected properties, and the
/// source line printed for an error made in a built-in module as `<internal source line>`.
fn collapse_frames(stderr: &str) -> String {
    let lines: Vec<&str> = stderr.split('\n').collect();
    let mut out: Vec<String> = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        let internal =
            line.starts_with("node:") && line.rsplit_once(':').is_some_and(|(_, n)| n.parse::<u32>().is_ok());
        let caret =
            lines.get(index + 2).is_some_and(|next| next.contains('^') && next.trim_start().chars().all(|c| c == '^'));
        if internal && caret {
            out.push("<internal source line>".into());
            index += 3;
        } else if line.starts_with("    at ") {
            let mut brace = false;
            while index < lines.len() && lines[index].starts_with("    at ") {
                brace = lines[index].ends_with(" {");
                index += 1;
            }
            out.push(format!("    at <frames>{}", if brace { " {" } else { "" }));
        } else {
            out.push(line.to_string());
            index += 1;
        }
    }
    out.join("\n")
}
