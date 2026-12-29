# Node compatibility in pi-js

Extensions run on pi-js, an embedded QuickJS runtime with Node 22 built-in modules. Upstream pi runs extensions on real Node. Thus each Node API that an extension can call is part of parity.

## Layout

| What | Where |
| --- | --- |
| Native code for a module | `crates/pi-js/src/node/`. Usually `<module>.rs`. Large modules add files such as `net_server.rs` or `tls_wrap.rs`. `crypto/` is a directory, and `worker_threads` is in `worker.rs`. |
| JavaScript for a module | `crates/pi-js/src/js/<module>.js` |
| Modules `require` can load | `NODE_BUILTINS` in `crates/pi-js/src/resolve/mod.rs` |
| Supported module list | `crates/pi-js/build/sources.rs` |
| APIs that throw `ERR_PI_UNSUPPORTED` | `UNSUPPORTED_APIS` in `crates/pi-js/src/unsupported.rs` |
| APIs that work but are different from Node | `DIFFERENCES` in the same file |
| Tests | `crates/pi-js/tests/node_*.rs` |
| The QuickJS engine, patched for top-level await, bytecode modules, `require` of ES modules, and Android bindgen (see `[patch.crates-io]` in `Cargo.toml`) | `vendor/rquickjs-sys` |
| Compiling modules ahead of an import | `crates/pi-js/src/modules/prefetch.rs`, `compile.rs` |

## Built-in modules

`crates/pi-js/build/main.rs` wraps each built-in in `build/sources.rs`, instruments its awaits, and compiles it with the host QuickJS. The binary embeds the bytecode and the wrapped source. On first `require`, `src/node/builtins.rs` loads that bytecode. Function source ranges refer to the embedded text for `Function.prototype.toString`.

## Compiling ahead of an import

Before pi loads extensions, up to four worker threads follow the static imports and top-level `require` calls of the extension files. They transpile each file, and compile ES modules to bytecode in QuickJS engines of their own. The JavaScript thread still reads and resolves each file. It loads the bytecode only when the file has the text the worker compiled, and compiles the source otherwise.

- Bytecode for extension files stays in the process that made it. pi does not write it to disk, because QuickJS cannot check bytecode it loads.
- For files of at least 4 KiB, pi caches the transpiled JavaScript, source map, and import and export lists in a binary file with a checksum. The key covers the source text, file type, transform options, and cache version. Registered sources and code supplied by load hooks stay in memory.
- The cache lives in `<agentDir>/cache/pi-js`. If the directory fails the same privacy check as the Node bootstrap, pi uses memory only. Up to four writes run in the background. The first write per runtime also removes entries older than seven days.
- Files with import attributes compile from source. Bytecode does not keep the attributes.
- The workers stop after 8,192 files or 64 MiB of source, and when the extensions are loaded. A single-core machine starts no workers.
- If a change makes a module behave differently, compare it with the prefetch off: run `taskset -c 0 pi` on Linux.

## Synchronous module hooks

`node:module.registerHooks` runs resolve and load hooks in the importing QuickJS context, newest first. They wrap the worker hooks from `module.register` for ES imports. CommonJS `require` and `createRequire` use the synchronous hooks. When the last synchronous hook deregisters, imports already in preparation finish linking and subsequent imports use the native loader unless a worker is registered. Loaded modules keep their identity. The synchronous default loader accepts local JSON imports without attributes, like pi's native loader.

Package exports use the default import or require conditions even if a hook changes `context.conditions`. CommonJS calls resolve hooks again for cached files. QuickJS queues dynamic imports, so await the import before deregistering its hooks. With both APIs active, nested `require` in worker-supplied CommonJS imported as ES modules can skip synchronous hooks. Hook-supplied TypeScript needs a TypeScript filename extension to select the transpiler.

## Node backend

The Node backend runs extensions on a real `node` process in place of QuickJS. Use it for extensions that need native addons, `child_process.fork`, or V8-only modules. The code is in `crates/pi-js/src/node_backend/`.

### Select the backend

| Where | Value |
| --- | --- |
| CLI | `--extension-runtime quickjs\|node\|auto` |
| Environment | `PI_EXTENSION_RUNTIME=quickjs\|node\|auto` |
| Settings | `"extensionRuntime": "quickjs"`, `"node"`, or `"auto"` in project or global `settings.json` |

- The order is CLI, then environment, then project settings, then global settings. The default is `quickjs`.
- `auto` uses Node when a loaded package requests `pi.runtime: "node"`, a JavaScript package declaring `pi.extensions` requires a higher Node major than QuickJS in `engines.node`, or pi finds a `.node` addon. For each extension, pi searches its directory and follows installed `dependencies` and `optionalDependencies` through the nearest `node_modules` directories. This includes packages npm places higher in the installation tree. The search covers four directory levels per package and up to 20,000 directory entries and dependency lookups per extension. Otherwise `auto` uses QuickJS. When only `engines.node` ranges ask for Node and the Node pi finds meets none of them, `auto` stays on QuickJS and warns once.
- pi looks for the nearest manifest up to eight levels above the entry. It includes `.pi/package.json` but does not search above `.pi` or across `node_modules`. Beyond three levels the package must match the entry's source directory or declare the entry in `pi.extensions`. A package declaring `>=22.19.0` alone stays on QuickJS in `auto`. The default and explicit QuickJS settings skip this check. Child hosts created through the extension SDK still use QuickJS.
- pi uses `PI_NODE_PATH` if set, otherwise the first `node` on `PATH`. The minimum version is Node 22. When Node is requested and misses a higher-major requirement, pi reports it once for the final extension set. For a package requiring Node 24.15 or later, use `PI_NODE_PATH=/opt/node24/bin/node pi --extension-runtime auto`.
- If Node is missing, too old, or does not start, pi shows one warning and uses QuickJS.
- The code that selects the backend is in `crates/pi-coding-agent/src/extensions/backend.rs`.

### How it works

- Extension code runs in a `worker_threads` Worker inside the `node` process. `JsHandle::interrupt` ends the worker.
- Module hooks resolve `pi` virtual modules and TypeScript files. On Node 22.15+ and 23.5+, pi uses `module.registerHooks`. On older Node 22 releases, pi uses `module.register` for ESM and a `Module._load` patch for CommonJS.
- TypeScript goes through the oxc transpiler of pi-js, as on QuickJS.
- The closure APIs `JsHandle::with`, `JsHandle::blocking_with`, and `JsHandle::post` return an error on Node, because the engine is in another process. Use the host function and `JsRef` APIs.
- pi writes the bootstrap scripts (`crates/pi-js/src/node_backend/js/`) to `node-<hash>` under the `cache_dir` option and starts `node` with them. pi-coding-agent sets `cache_dir` to `<agentDir>/cache/pi-js-node` for the Node backend. pi creates both directories with mode 700 and refuses them when another user owns them or their permissions are wider. With no `cache_dir`, the scripts go to a new temporary directory that pi removes at shutdown.
- Protocol messages go over a loopback TCP connection (`transport.rs`), one JSON message per line. Rust listens on `127.0.0.1:0` and passes the port and a random 32-byte hex token in `PI_NODE_BACKEND_PORT` and `PI_NODE_BACKEND_TOKEN`. `main.cjs` removes both from `process.env`, connects, and sends the token as its first line. Rust accepts the first connection with the correct token, compares tokens in constant time, and closes the listener.
- The stdin of `node` is `/dev/null`. Its stdout and stderr go to the runtime's `OutputSink` as raw bytes, so output from children spawned with `stdio: "inherit"`, `fs.writeSync(1, ...)`, and native addons reaches the sink, as on QuickJS with a non-process sink. Children spawned with `stdio: "inherit"` see a pipe, also when the sink is `StdOutput`. Node resets the terminal mode it saw at startup when it exits, so pi does not give it the terminal.
- Shutdown ends the socket, waits up to 2 s for `node`, then kills it. The stdout and stderr forwarder threads are detached, so a grandchild that holds them open does not delay shutdown. Waiting calls check every 250 ms that `node` still runs, and fail with `ERR_PI_NODE_EXITED` when it is gone.
- A sync host call from the worker waits on a `SharedArrayBuffer` with `Atomics.wait` until the reply comes back. Sync host functions run on the Rust bridge thread. A blocking `JsRef` call from that thread fails, as it does on the QuickJS thread.
- A `JsRef` is an id in a table in the worker. Dropping the last clone in Rust releases it.
- `process.exit` in an extension calls the `on_exit` callback and ends the worker. If `node` exits, pending calls fail with `ERR_PI_NODE_EXITED`.
- Stack traces show positions in the transpiled code. They are not mapped back to the TypeScript source.

Version-specific workarounds in `worker_modules.cjs` and `hooks.mjs`:

- Node 22.x with `module.registerHooks`: a CommonJS file that `import()` loads gets a `require` that cannot load ES modules (`internal/modules/esm/translators`, `loadCJSModule`). The load hook returns the internal format `"commonjs-sync"` for those files, so the CommonJS loader runs them. This depends on a Node internal name. Check it when a new Node 22 release breaks the tests. Node 23 and later do not need it.
- Node 22.0 to 22.14 (`module.register`): Node reads re-exported CommonJS files from disk to list their exports, and registered sources are not on disk. The load hook writes `require(x)` as `require.call(void 0, x)` in CommonJS that Rust supplies, so the export scan skips those calls. `require_rewrite.mjs` does the rewrite and skips strings, template text, comments, and regular expression literals. It finds a regular expression literal from the token before the `/`; a `/` after `)` counts as division.
- Node 22.0 to 22.14: the `MessagePort` of the hooks thread must stay referenced. With `port.unref()`, replies do not wake the hooks thread and imports hang.

### Test on Node

Set `PI_EXTENSION_RUNTIME=node` to run the extension tests on Node. The harness in `crates/pi-coding-agent/tests/extensions/harness.rs` then fails a test if the runner fell back to QuickJS.

```sh
PI_EXTENSION_RUNTIME=node cargo test -p pi-coding-agent --test integration --no-fail-fast extensions::
cargo test -p pi-js --test integration -- node_backend:: node_backend_modules:: node_backend_transport::
```

The pi-js Node tests skip with a message when no Node 22 or later is found. Set `PI_NODE_PATH` to test one Node version, for example Node 22.14 for the `module.register` path. CI runs them on Node 22. Node 22 (libuv 1.51) and pi-js truncate `fs.utimes` times to microseconds, and Node 24 (libuv 1.52.1) keeps nanoseconds. Thus `node_fs::file_and_directory_timestamps_match_real_node` compares whole microseconds when the control is Node 23 or later.

## Close a gap

1. Pick an entry from `UNSUPPORTED_APIS` or `DIFFERENCES`. Read how Node 22 behaves. Include the error codes and messages.
2. Use the structure of a module that already works (for example `net`, `zlib`, or `worker_threads`). Keep new files under 480 lines.
3. Remove or reword the entry in `unsupported.rs` in the same change.
4. Add a test that compares the result with the Node 22 output. To get the expected JSON, run the script under real Node 22. Paste the JSON into the test.
5. Do not add a crate before you ask. You can use a crate that is already in `Cargo.lock`, or a feature of an existing dependency. It must build for every release target.

## Test rules

- Use only localhost. Get temporary directories from `tempdir()`. Do not use real AI providers.
- Do not depend on tight timing. Wait for events. Do not sleep for a fixed delay.
- If a script can hang, wrap it in `run_cjs_within`. Record each step in a `stage` file ([CI triage](ci-triage.md#hangs-and-flaky-tests)).
- Windows is different for paths, named pipes, and the transfer of handles. Skip a Windows-only difference as the other tests do. Give the reason in the skip message.

## Checks

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test -p pi-js --locked --no-fail-fast
cargo zigbuild --target x86_64-pc-windows-gnu -p pi-js --tests
cargo zigbuild --target armv7-unknown-linux-musleabihf -p pi-js
```
