//! What pi-js does not provide from Node on the QuickJS backend. Every listed module and API
//! throws an `Error` with code `ERR_PI_UNSUPPORTED` and the message "<api> is not supported in
//! pi-rust". The Node backend ([`crate::node_backend`]) runs real Node and has none of these gaps.

use crate::resolve::NODE_BUILTINS;

/// Built-in modules that throw on `require` or `import` (with or without `node:`).
pub fn unsupported_modules() -> Vec<&'static str> {
    let supported: Vec<&str> = crate::node::supported_modules().collect();
    NODE_BUILTINS.iter().copied().filter(|name| !supported.contains(name)).collect()
}

/// Built-in modules that load, in Node's naming without the `node:` prefix.
pub fn supported_modules() -> Vec<&'static str> {
    crate::node::supported_modules().collect()
}

/// APIs inside supported modules that throw the unsupported error.
pub const UNSUPPORTED_APIS: &[&str] = &[
    "crypto: ciphers outside AES (CBC, CTR, ECB, CFB, OFB, GCM, CCM, OCB), DES, 3DES, and ChaCha20-Poly1305 \
     (for example aes-128-cfb8, aes-*-xts, camellia, bf, rc4), AES-GCM IVs longer than 16 bytes other than \
     32 or 64, AES-OCB IVs other than 8, 12, or 15 bytes and tags other than 8, 12, or 16, RSA keys that Node \
     imports and rejects only when used (an even or zero modulus, an exponent that is even or outside 3 to \
     2^33-1, a public key modulus over 16384 bits, d >= n, or p = q) fail at import with \
     ERR_OSSL_UNSUPPORTED, DSA sizes other than 1024/160, 2048/224, 2048/256, and 3072/256, private key \
     encryption with ciphers other than AES-CBC and 3DES-CBC (or PBES1), structuredClone and postMessage of \
     a CryptoKey (DataCloneError) or a KeyObject (a plain object), and setFips",
    "child_process: stdio entries that are pipe streams, such as another child's pipes, descriptors 0 to 2 at \
     an index above 2, and on Windows sockets and anything but 'ignore' above index 2; sending handles other \
     than TCP net.Socket and net.Server objects over IPC (ERR_INVALID_HANDLE_TYPE), such as Unix socket or pipe \
     servers, TLS sockets, and dgram sockets",
    "cluster: workers sharing Unix socket or named pipe servers, and TLS servers (each worker listens on its own)",
    "net: sockets and servers from a file descriptor or an existing handle, and reusePort outside Linux \
     (ENOTSUP, as in libuv)",
    "tls: pfx (no PKCS#12 parser is bundled) and TLS before 1.2",
    "http2: performServerHandshake, altsvc and origin frames (ignored), and stream priority (h2 sends no \
     PRIORITY frames)",
    "dgram: IPv6 source-specific membership on Windows, and bind with a file descriptor",
    "process: dlopen (native .node addons; supported on the Node backend), and the process.binding members \
     backed by Node's C++ handles and state: all of async_wrap, contextify, crypto, fs, fs_event_wrap, icu, \
     inspector, js_stream, process_wrap, signal_wrap, spawn_sync, tls_wrap, and v8, the handle classes of \
     cares_wrap, pipe_wrap, stream_wrap, tcp_wrap, tty_wrap, and udp_wrap, \
     stream_wrap.streamBaseState, url apart from domainToASCII, domainToUnicode, and canParse, zlib apart \
     from crc32, and uv.errname of a number that is not negative (Node aborts)",
    "v8: queryObjects",
    "vm: SourceTextModule, SyntheticModule, and Module (Node needs --experimental-vm-modules for them), \
     and breakOnSigint (accepted and ignored)",
    "worker_threads: worker.getHeapSnapshot",
    "sqlite: createSession, applyChangeset, enableLoadExtension(true), and loadExtension (the bundled SQLite \
     has no session extension, and native extensions do not load)",
    "test: coverage (the lcov reporter)",
    "inspector: open (there is no DevTools server to attach to)",
    "WebAssembly: shared memories (Memory with shared: true, and modules using threads and atomics fail to \
     compile), and exception handling (Tag and Exception throw, JSTag is absent, and modules using it fail \
     to compile)",
];

/// Supported behavior that differs from Node.
pub const DIFFERENCES: &[&str] = &[
    "errors: runtime, parser, and RegExp errors use V8's wording; an expression over 1 KB prints as \
     (intermediate value), and a yield* in a statement over 1 KB names no value; some built-in argument \
     checks keep QuickJS's short messages, such as \"not an object\", where V8 names the method; \
     destructuring a pattern nested in another pattern, or a parameter with a default, can name the \
     value differently",
    "RegExp: modifier groups such as (?i:a) and a capture group name repeated in different alternatives \
     are accepted (ES2025); Node 22 rejects both",
    "Intl: NumberFormat, DateTimeFormat, PluralRules and Collator use English rules. String.prototype.localeCompare \
     validates locale lists but compares normalized code points rather than using ICU collation",
    "url: fileURLToPath accepts the windows option, but pathToFileURL always uses the host platform",
    "util.inspect: showProxy does not expose the proxy's target and handler",
    "Blob: unlike file-backed Blobs, in-memory Blobs merge their parts into one stream chunk, lack \
     BYOB readers, keep the UTF-8 BOM in text(), and use typed-array bounds for slice()",
    "fetch: a Request shares its input AbortSignal instead of creating a dependent signal. Request \
     and Response can accept a locked or disturbed stream as an explicit body",
    "buffer: Buffer.fill with a number uses typed-array offset handling rather than Node's range checks",
    "child_process: when the embedder sets an output sink, stdio 'inherit' sends a child's stdout and \
     stderr to the sink instead of the real terminal and gives its stdin no input (with the default \
     output, children inherit the real descriptors)",
    "child_process: spawnSync treats a Buffer or string stdio entry as 'pipe' (Node drops the entry and \
     shifts the later ones down)",
    "child_process.fork, and spawning process.execPath, run the script in this binary's JavaScript runner \
     (PI_JS_FORK) on the QuickJS backend, with IPC over a Unix socket or Windows named pipe; the Node \
     backend runs them on real Node",
    "child_process.fork: the QuickJS runner drops all inherited eval and print options. Node 22 \
     can replay the parent instead of the child file with inline or repeated eval options",
    "PI_JS_FORK: unsettled module input exits with code 13. QuickJS cannot locate the suspended \
     statement for Node's warning when a dependency or a for-await loop is pending",
    "PI_JS_FORK: --input-type supports explicit JavaScript and TypeScript modes. TypeScript uses oxc, \
     so parser diagnostics and the source printed for errors can differ from Node. Without an explicit \
     input type the runner evaluates strings as scripts rather than detecting ESM and TypeScript",
    "CompressionStream and DecompressionStream reject a chunk that is not a string, TypedArray, DataView, \
     or ArrayBuffer (ERR_INVALID_ARG_TYPE, null as ERR_STREAM_NULL_VALUES) and accept an ArrayBuffer, as \
     Node 24 does; Node 22 leaves the write of such a chunk, and of an ArrayBuffer, pending",
    "tty.ReadStream works only for descriptor 0 (process.stdin); other descriptors fail with ERR_TTY_INIT_FAILED",
    "perf_hooks: every 'gc' entry has kind NODE_PERFORMANCE_GC_MAJOR and flags 0, as QuickJS only runs \
     full collections; Http2Session entries count the frames and bytes of the h2 crate, which can differ \
     from nghttp2's",
    "process.exit calls the embedder's on_exit callback when one is set, so the host process can keep \
     running; the runtime then runs no more JavaScript. process.binding('natives') lists only the public \
     built-in modules, with this runtime's JavaScript sources",
    "os.freemem and os.totalmem come from /proc, sysctl, or vm_stat; os.cpus reports zero times on \
     platforms other than Linux, macOS, and Windows",
    "readline: Ctrl+Z emits SIGTSTP on Unix but does not suspend the host or emit SIGCONT",
    "module.registerHooks: package exports use the built-in import or require conditions even when a \
     hook changes context.conditions; CommonJS resolves a request again on a cache hit; TypeScript \
     sources need a TypeScript filename extension; hook handles omit Node's private identifier symbol; \
     import() resolves in a queued job; nested require in worker-supplied CommonJS imported from ESM \
     can skip synchronous hooks",
    "module.register: CommonJS source returned by a load hook can require an ES module here; \
     Node 22.22.2 throws a TypeError reading exports",
    "import of a CommonJS file, as with jiti: a name Node's export scan misses still imports when the file \
     sets it, a namespace gains such names once the file ran, and the default export is exports.default \
     when __esModule is set (Node's is module.exports); an import of a name the file lacks fails after the \
     file ran, not before; a re-exported file that does not parse adds no names, where Node's lexer reads \
     through the syntax error",
    "async_hooks: createHook sees AsyncResource objects only, not timers, promises, or I/O; async context \
     follows explicit awaits through a source rewrite, and an await with a store set takes one extra \
     microtask; for-await loops in extension code do not restore the store",
    "v8: heap statistics come from QuickJS memory use, heap snapshots have no nodes, setFlagsFromString \
     and promiseHooks do nothing, and strings with only Latin-1 characters always count as one-byte",
    "dns: host names go through UTS #46 (the idna crate) rather than ada, so a name only ada accepts, such \
     as one with an xn-- label that decodes to ASCII, fails lookup with EINVAL and resolves as the root \
     name. The resolver rereads system settings and the hosts file in the background, where c-ares reads \
     settings once per channel and the hosts file when it changes. Windows uses adapter metrics alone when \
     the route table is unavailable and accepts only SystemRoot and windir variables in the registry hosts \
     path",
    "crypto: X509Certificate reports 'wrong tag' for most malformed DER in a PEM block, where OpenSSL can \
     name a more specific ASN.1 error; verify returns false for SHA-224 and SHA-3 signatures and for RSA-PSS \
     with an MGF1 digest other than the signature digest; postMessage does not clone X509Certificate objects",
    "tls: servers emit secureConnection but no connection event before the handshake; getCertificate \
     returns null and getX509Certificate returns undefined; ciphers, ecdhCurve, \
     and other OpenSSL tuning options are ignored; a session Buffer is an opaque handle that works only in \
     this process, as rustls cannot serialize sessions; SNICallback gets the server as `this` and also \
     runs for handshakes that resume a session",
    "http: a server that answers a client error itself (no clientError listener) ends the socket and \
     destroys it once the 400, 408, 413, or 431 response is written, where Node destroys it at once; \
     --insecure-http-parser and --max-http-header-size in NODE_OPTIONS are read when node:http first \
     loads, so a change to process.env.NODE_OPTIONS before then still applies",
    "http2: sessions run on the h2 crate: ping sends an opaque payload and reports the caller's payload back, \
     settings after connect send only initialWindowSize and customSettings, the custom ones in a \
     SETTINGS frame of their own, a client's goaway sends no GOAWAY frame, received \
     data is not flow-controlled by the reader, closing a pushed stream on the client sends no RST_STREAM, \
     and session and stream state objects are approximate",
    "child_process: bytes a sent socket read but did not emit as 'data' are dropped; internalMessage listeners \
     get received descriptors as objects with only close() instead of raw TCP handles; a stray handle ACK or NACK \
     is ignored instead of asserting; resends use a flat wrapper instead of nested net.Native wrappers, and a \
     failed resend releases its copy and queue instead of leaving the handle pending",
    "child_process (non-Linux Unix): a child spawned on another thread between receiving an IPC socket \
     and marking it close-on-exec can inherit it; Node's macOS posix_spawn path closes inherited descriptors",
    "dgram: addMembership, dropMembership, and the source-specific variants need a bound socket (Node \
     binds an unbound one to a random port first)",
    "cluster: round-robin hands each connection to the next connected worker in turn rather than to the \
     next free one; a connection queued to a worker that disconnects is not reclaimed; and the primary does not \
     report worker server errors with Node's exact errno text",
    "vm: a context is a separate QuickJS context whose globals forward to the contextified object; \
     `this` and `globalThis` inside it are that context's own global, not the object, globals the code \
     declares are copied to the object when each run ends, cached data is accepted but not used, and \
     microtaskMode 'afterEvaluate' runs every pending microtask of the runtime after the script",
    "worker_threads: QuickJS has one heap, so resourceLimits.maxYoungGenerationSizeMb sets how much a \
     worker allocates between garbage collections, and codeRangeSizeMb is reported but limits nothing",
    "worker_threads: postMessageToThread rejects an untimed send when its destination exits without \
     replying instead of leaving it pending. A nested worker orphaned by its parent's exit is removed \
     from the routing table rather than timing out on later sends",
    "zlib: deflate output can differ in bytes from Node's zlib (zlib-rs); memLevel and strategy are \
     validated but not applied; brotli error codes come from the Rust decoder",
    "sqlite: all(), get(), and run() prepare a StatementSync's SQL through the connection's statement \
     cache on each call, and iterate() prepares its own copy that the statement's iterators share",
    "test: each result prints as soon as its test finishes, so console output from tests interleaves with \
     the report differently than in Node; subtests run one at a time (concurrency is accepted and \
     ignored); --test-only, --experimental-test-coverage, and module mocks are not available; run() loads \
     test files in this runtime instead of child processes, so an ES module file runs only on its first \
     load; t.filePath, and so the default snapshot file, is the file that declared the test rather than \
     the entry file; the spec reporter prints no colors; source locations come from QuickJS stack frames, whose \
     columns can differ from V8's",
    "repl: terminal mode edits lines through readline but has no completion, previews, or colors, and \
     there is no history file or .editor mode; top-level await keeps a single const, let, or var declaration per line visible afterwards; \
     lines that arrive during an asynchronous evaluation wait for it; the context is a vm context, so \
     globalThis inside it is not the context object (see vm)",
    "inspector: sessions run in this runtime and cover Runtime (evaluation, remote objects, properties, \
     calls, console notifications), HeapProfiler (an empty snapshot), Schema, and NodeRuntime; Debugger, \
     Profiler, and Network methods fail with error -32601 because QuickJS has no V8 inspector; console \
     messages from before Runtime.enable are not replayed; url() returns undefined",
    "WebAssembly: modules run on the wasmi interpreter, which is much slower than V8 and also accepts \
     memory64; messages for compile errors (other than bad headers), instantiation failures, and \
     float-to-integer overflow traps use wasmi's wording; error stacks have no Wasm frames; modules, \
     instances, and values passed as externref stay alive until the runtime ends",
    "wasi: the system calls are JavaScript over the fs module: symbolic links inside a preopened \
     directory are followed without a sandbox check, poll_oneoff reports descriptors ready at once and \
     blocks the thread for clock subscriptions, proc_raise returns ENOSYS, sockets are not available, \
     stdio descriptors report the rights of a character device when the runtime's output is not a real \
     descriptor, and returnOnExit: false exits through process.exit (so 'exit' listeners run)",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_unsupported_modules() {
        let unsupported = unsupported_modules();
        assert!(unsupported.is_empty(), "{unsupported:?}");
        let supported = supported_modules();
        for name in [
            "fs",
            "fs/promises",
            "child_process",
            "crypto",
            "stream/web",
            "assert/strict",
            "readline",
            "zlib",
            "v8",
            "net",
            "http",
            "https",
            "http2",
            "vm",
            "worker_threads",
            "cluster",
            "sqlite",
            "test",
            "test/reporters",
            "repl",
            "inspector",
            "inspector/promises",
            "wasi",
        ] {
            assert!(supported.contains(&name) && !unsupported.contains(&name), "{name}");
        }
    }
}
