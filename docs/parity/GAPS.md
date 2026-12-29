# Open parity gaps

Last reviewed 2026-12-26 against upstream `main` at `9f3396b95` (2026-12-26). The daily [parity report](README.md#daily-gap-check) finds new gaps. This file keeps the gaps that need a decision or a plan. Remove an entry in the PR that closes the gap.

## Upstream commits not yet ported

The 2026-12-26 review compared `9f3396b95` with pi-rust `971e9b5d`. Counts as of 2026-12-27: 1,896 commits since the sync point `531340f10`, including 691 documentation, test, or chore changes. Of the other 1,205, pi-rust covers 220, the allowlist accounts for 124, and 861 remain open. The first open fix is `479d6e5e2` in pi-env.

Open commits by package: 587 chord, 139 coding-agent, 83 ai, 62 durable, 38 env, 31 tui, 4 agent, 2 evals, 2 mcp, and 1 telemetry. Each commit counts once per package it touches. Of these, 577 touch only chord.

The open set includes `a92283056`. pi-rust `6c081921` ports its draft-tracker regression cases, but the older tracker differences remain.

The allowlist covers commits that pi-rust ported under a message that names the upstream issue instead of the SHA. It also covers revert pairs, npm, vitest, example, and TypeScript-only changes, and the Pi Roam, Radius relay, p2, and pi-images host commits, because pi-rust has none of those hosts. Catalog-only fixes are not allowlisted. They land with the next catalog regeneration (see [Model catalog](#model-catalog)). `177e2ad7e` is allowlisted as catalog state, and PR #191 added the OpenCode endpoint test expectations. Neither is a full parity claim. The conditional upstream Node oracle remains unrun.

## Model catalog

The Parity run of 2026-12-26 lists 34 providers whose models differ from upstream (upstream 1980 models, pi-rust 1787). A full regeneration with `cargo xtask models` adds 537 models, removes 348, and changes 663. It waits on these unported pi-ai commits:

- `9a8156376` and `c80b089fb`: the OpenRouter chat image and `openrouter-images` APIs of the new image models.
- `c2f3a5cea`, `9553d5834`, and `604359311`: the `pi-decision` classifier API.
- `39bfcfca1`: the `pi-image` API.
- `3e4f87265`: the `qwen-token-plan-individual-cn` provider.
- `e456b5e5d`: the `google-interactions` API and the `google-ai-ultra` provider. Upstream's Google OAuth client is approved for pi only, so pi-rust needs its own client registration.

The new data also drops the 573 `supportsDeveloperRole: false` flags, which needs the `system` role default of `b82477b7b` (ported in #550). The regeneration PR also updates the defaults in `model_resolver.rs` and the counts in `crates/pi-ai/tests/catalog.rs`. The new `discount` field blocks nothing.

## Deferred work

- **Transcript hover and embedded components.** Pointer moves lack a matching leave event. Terminal multiplexers can drop moves. Blocks support lines and click regions, not embedded JS components.
- **Built-in renderer state through `next()`.** JS decorators need a handle to the UI thread's component to preserve edit previews and elapsed time.
- **TUI methods in factories.** `showOverlay`, `setFocus`, `addInputListener` and `queryTerminalColors` need synchronous handles before mount.
- **Overlay timing.** The `overlayOptions` factory and `unfocus(options)` need to match upstream's mount and focus order.
- **Terminal handoff.** `stop()` must release the terminal before a synchronous child runs. `start()` must reclaim it after the child exits.
- **Kitty key releases.** The bundled JS key parser does not negotiate key release events.
- **Autocomplete factories.** `addAutocompleteProvider` keeps its factory when pi rebuilds the provider chain.
- **Extension hooks.** #600 and #609 track `registerHooks`.
- **Durable code-mode namespaces declared by extensions** (upstream `5e24c6b1f`, `e69eb3ce0`, `2f824e0f4`). pi-durable keeps prefix namespaces (`CodemodeNamespace::prefix`); `api()`, the `codemode` section, and `discovery_catalog()` read them. The durable park of scripts that wait only on parked nested calls (upstream #12026, `f3317eaa9`..`52d0ff095`) and the nested-call summaries (`49d1f9cc2`, `f8ef0f3d8`) are not ported.
- **Word segmentation of Han and Thai text in tool search** (upstream `79006f061`). The ranker segments with Unicode UAX #29 (`unicode-segmentation`), not ICU's dictionary: Han and Thai text split into single characters, which still match a query.
- **Durable pending namespaces without extension and tool namespaces** (the durable part of upstream `d3a56cf94`). Extensions declare code-mode namespaces only with `Extension::namespaces`, because pi-durable has no `Extension.namespace` or `ToolRegistration.namespace` (upstream `5e24c6b1f`, `e69eb3ce0`). Durable code mode lists the declared namespaces after the configured `CodemodeNamespace` prefixes and groups each one's tools by the `<name>__` prefix that pending namespaces require.
- **Tools that park** (upstream `473515f9c`). pi-durable ports only the park that pending namespaces need: a nested call to a missing tool of a pending namespace sleeps in phase `call`, and a registry change or an open wakes it. Signals, tools that return a park, `before_tool` gates that sleep, the `parked` phase, and hook tasks are not ported. `pi.tool` is version 5 as upstream, without version 4's `parked` phase or the `wake` and `checkpoint` fields of `execute`, so a stored upstream call in phase `parked` faults.

- **One copy of the partial message per streamed delta.** Since upstream `f715a15c1`, `pi_ai::streaming_json` parses tool-call arguments once per delta. Each `AssistantMessageEvent` still has a full copy of the partial message. Thus a very large tool call costs more per delta as it grows. A change that removes that copy also changes the public event API.
- **Entry objects of `ctx.sessionManager` reads.** `getEntries()` and `getBranch()` of an extension's own session return the same entry objects on each call, and message entries hold the objects that `message_end` handlers received (`host/context.js`). The `context` of `turn_end` and `agent_before_settle` holds them too. `getBranch()` walks the `parentId` each entry had when it was read, not the field of the returned object, so a changed `parentId` does not move later paths as it does upstream. The other reads, such as `getEntry`, `getLeafEntry`, and `getTree`, return new copies, and changes to returned entries do not reach the session. Upstream returns its own entry objects from all reads. Serving these reads from the same entries would close the gap.
- **Vendored QuickJS patch.** pi-js builds QuickJS from `vendor/rquickjs-sys` (rquickjs-sys 0.14.0, `[patch.crates-io]` in `Cargo.toml`). It adds one line to `js_async_module_execution_fulfilled` in `quickjs.c`: a module that waited only for an async dependency clears `async_evaluation` when it runs, as ECMA-262 `AsyncModuleExecutionFulfilled` requires. Without it, a later dynamic import of that module never settles, and pi-mcp-adapter hangs at startup. QuickJS-ng `master` still has the bug. Remove the copy when a release of rquickjs-sys has the fix.
- **Tool argument checks** (the coercion part of upstream `6536f8012`). Tool validation skips `unevaluatedProperties`, `unevaluatedItems`, and `$dynamicRef`, and resolves `$id` only by exact match. The format set is TypeBox's, not the larger pi-schema set. An invalid `pattern` is ignored where upstream throws, and `multipleOf` uses a tolerance instead of exact decimals.
- **Temporary output files** (`8209929fb`). Rust discards errors when it closes these files.
- **`HarnessOptions.models` as a function** (upstream `7ec1f648e`). This item is not planned. Settings are already a function here, and a `Models` implementation can change its catalog at runtime. The commit is older than the synced commit, so the report does not list it.

## Chord v2

Upstream deleted the chord2 host runtime ("Chord v1") on 2026-11-03 (`ed4f48840`, `e9c0ff4d8`) and replaced it with Chord v2 (`93029a0f1`). The last release of the old runtime is chord@1.5.0 (`f9a263655`). pi-chord `host2` stays at that release. It is ported through `9a3ca68bd` and the routed-host admission fix `c09c98d7d`, without the pi-schema part of `be039fb31`. No pi-rust crate uses host2.

Most open chord commits cover Chord v2 storage, follows, lists, links, the codec, plugins, surfaces, and review changes. In `host2`, process pauses no longer count toward the heartbeat timeout (`9f7d909f8`). Chord v2 and Durable's `StoreStorage` on the v2 store (`14b4c56e5`) are separate projects.

These smaller upstream fixes apply to pi-rust code now and are still open:

- `64dec65b9`: keep the process lock in a fixed per-user directory, not under `$TMPDIR`, and add `processLockState`.
- Telemetry SQLite schema v2 (`ff33ef42c`, `d84a9b8f1`) uses integer microseconds. pi-durable has written v2 since `971e9b5d`. `renderTrace` escapes control characters (`378d45a05`). The pi-telemetry clock, `ingest()`, and the read-only store remain open.

## chord2 differences

These are the intentional differences between pi-chord's `host2` and upstream chord@1.5.0:

- Hosts get facets from a `FacetLoader`, because upstream's Node module loader (`loader.ts`) cannot be ported. Thus `7d75a0e3e` does not apply. In that commit, the loader registers every facet root before it imports one. The children of a cluster reload load the named modules through their own `FacetLoader`.
- Factories are synchronous, and `Subscribable::subscribe` cannot fail. A listener's `select` or its resource fails instead.
- `Declare::on_select` takes a key for the identity of `select`. Upstream compares the source text of the function. A reload keeps the subscription while the resource and the key stay the same.
- `Host::host_object` returns the host's own reference to a `lifetime: "host"` object. Upstream tests read the private `hostObjects`.
- Upstream `4a5d37291` moved `OutputBuffer` and `Progress` into `@earendil-works/chord/output`. pi-rust keeps them in pi-durable (`harness/output.rs` and `harness/progress.rs`).
- `Change::append_text` (upstream `appendText`) records an append op and does not compare the strings. But the new string is still a copy. A JSON string is an immutable shared `Arc<str>`, so each append costs O(length) instead of O(text). It takes the path of the object that holds the key, because a Rust draft is a `&mut Json` and not a proxy.
- Durable calls `observe_commits()` observers inside Storage's `adopt`, immediately after the Session's own observers. Upstream (`8b0caefc2`) runs them one microtask later. Rust has no microtask queue, and a spawned task can run after the waits that the commit resolves. A telemetry `add_event` or metric cannot fail in Rust, so there is no `host_error` report for `"telemetry"`.
- Tests: fake timers are real short timers. `Weak` sentinels replace `FinalizationRegistry` with a forced garbage collection (GC). The review test "a commit that still fails midway" is not ported. That test patches the `startTasks` of an object, and Rust code cannot do that.
- The tutorial test (upstream `test/tutorial.test.ts`) is in `chord2_tutorial.rs` and `chord2_tutorial_reload.rs`, with one test for each section. Its drift check compares `docs/tutorial.md` with the TypeScript examples in the test. That check is not ported, because pi-rust has no TypeScript copy of the examples.

## Upstream commits that do not apply

These commits are older than the synced commit, so the report no longer lists them.

- `ea25697e9` managed install markers with a byte order mark (BOM). `pi update --self` replaces the release binary in place (update/install.rs). There is no managed-install.json marker.
- `16f5f0af4` IndexedDbStorage: a browser storage backend. pi-rust has no browser build.
- `c661bc574` drops the shared MCP types block from durable code mode. pi-codemode never had it, so the port of `8bb180bec` already renders the section without it.
- `4c25119f5` replicates durable storages as a commit log, and `cae9fd28a` reverts it. The pair is a net zero change.
- `2685de7a1`, `66c2fa3d7`, and `936e5f40a` update or drop npm dependencies. pi-rust has no npm dependencies.
- `476a303c1` drops an `npm ci` override for managed installs. `pi update --self` downloads release archives and does not use npm.
- `c8ec752cf` skips `fd` and `rg` downloads on unsupported architectures. pi-rust never downloads them, because `grep` and `find` use the `ignore` crate.
- `531340f10` deletes root npm shim files of the TypeScript ai package. pi-rust has no npm package layout.
- The V8 string retention parts of `f715a15c1` (chord `ownedSlice`, bounded error excerpts) do not apply, because Rust strings own their bytes. The rest of the commit is ported.

## Extension runtime (pi-js)

[Pre-import loaders](../extensions/loaders.md) are a pi-rust addition for user packages. Unclaimed files use the configured runtime.

QuickJS uses Node 22.22.2 (ICU 78.2) list patterns for `Intl.ListFormat`. Other formatters use English rules. `String.prototype.localeCompare` validates locales but compares normalized code points.

QuickJS handles these DNS record queries locally, including when an extension calls `setServers()`. Names under `localhost` resolve to loopback. Loopback PTR queries return `localhost`, or the hosts-file aliases when the system checks that file first. The `onion` and `invalid` zones return `ENOTFOUND`. These rules apply after decoding DNS labels. A hostname that fails IDNA conversion returns `EBADNAME`. The root name `.` remains valid.

QuickJS accepts messages marked as DNS responses and ignores UDP datagrams that lack the pending query's transaction ID. A malformed reply with the matching ID returns `EBADRESP`. QuickJS keeps an empty system server list when discovery finds none. A query that requires a server then returns `UNKNOWN_ARES_ERROR`.

System DNS settings and the hosts file each have a five-second cache. A read after that starts a background refresh. If a refresh is still pending five seconds later, new lookups of that data see an empty snapshot until the read completes. Existing resolvers keep their configured server list.

Windows uses the system route table and adapter metrics to rank servers and uses adapter metrics alone if the route table is unavailable. The registry hosts directory may be absolute or start with `%SystemRoot%` or `%windir%`. QuickJS skips directories that depend on other environment variables. If the registry utility is unavailable, it uses the default hosts directory.

QuickJS child processes run `--eval` and stdin as scripts unless `--input-type` selects a module or TypeScript. Node 22 also detects these formats automatically. TypeScript diagnostics can differ because QuickJS uses oxc. Unsettled top-level await exits with code 13, but QuickJS can omit the warning when a dependency or a `for await` loop is pending. `fork()` drops all inherited eval and print options because Node 22 can replay the parent with inline or repeated eval options.

IPC handle retries use a flat wrapper instead of Node's nested `net.Native` wrapper. Internal listeners receive descriptors with only `close()`, stray acknowledgements are ignored, and failed retries release their copies and queues. A cluster connection queued to a worker that disconnects is not reclaimed. These limits are listed in `crates/pi-js/src/unsupported.rs`.

`crates/pi-js/src/unsupported.rs` is the full list. Open items that need a decision:

- **TLS `pfx`** needs a PKCS#12 parser, which is a new dependency. Ask before adding one.
- **TLS before 1.2** cannot work. rustls supports only TLS 1.2 and 1.3.
- **Byte-identical zlib output**: zlib-rs output can have different bytes from Node's zlib output. `memLevel` and `strategy` have no effect.
- **V8-only features** depend on V8 internals that QuickJS does not have. These features are heap snapshots with nodes, `v8.queryObjects`, `inspector.open`, and full `async_hooks` coverage of timers, promises, and I/O.

The Node backend (`extensionRuntime: "node"`, see [Node backend](../agents/node-compat.md#node-backend)) closes these items when it is selected. On the default QuickJS backend they stay open.

- `child_process.fork` and spawning `process.execPath` start a real Node process.
- `process.dlopen` and native `.node` addons load.
- V8-only modules and features work: `v8` heap snapshots and `queryObjects`, `inspector.open`, and full `async_hooks` coverage.

These packages of the [npm package audits](extension-packages.md) load native npm addons: Chat and AgentFS, pi-deltabox (`process.dlopen`), @ff-labs/pi-fff (`ffi-rs`), and @onkernel/browser-loop (`sharp`). Run them with Node 22 or later and `--extension-runtime auto`.

`structuredClone` and `postMessage` of a `CryptoKey` throw `DataCloneError`, and a `KeyObject` arrives as a plain object. Both need host objects in the structured clone.

## Extension module exports

Section 8 of the parity report compares the runtime exports of each module in upstream `virtual-modules.ts` with the bundled module. Run `cargo xtask parity --upstream <checkout>` to get the current list. On 2026-12-26 the report found 3 missing exports. `generateChatImagesOpenRouter` of `@earendil-works/pi-ai/compat` waits on `9a8156376` and `c80b089fb`. `googleInteractionsApi` of `@earendil-works/pi-ai/compat` and `googleAiUltraProvider` of `@earendil-works/pi-ai/providers/all` wait on `e456b5e5d`.

pi-rust also has 11 exports that upstream does not have. Most come from vendored files that are older than upstream. They stay until those files are refreshed, because an extension can still import them:

- `@earendil-works/pi-ai/compat`: `supportsXhigh` (removed upstream in `80f06d363`), `clearApiProviders` (removed in `129eb460c`), and `AssistantMessageFrameEncoder` and `reduceAssistantMessageFrames` (removed in `b39979799`). `apiProviders` is the registry map of `host/ai.js`, which upstream never exported.
- `@earendil-works/pi-coding-agent`: `keyDisplayText` and `formatKeyText`, which upstream renamed in `91bacac73`.
- `sanitizeSurrogates` of `@earendil-works/pi-ai/compat`, and `APP_NAME`, `GREP_MAX_LINE_LENGTH`, and `theme` of `@earendil-works/pi-coding-agent`. Upstream has these names in internal modules but does not export them from the package.

These exports are present, but they throw `ERR_PI_UNSUPPORTED`:

- `@earendil-works/pi-ai/compat`: `setBedrockProviderModule` and `setBedrockProviderLoader`. Amazon Bedrock streams in Rust, so there is no Node Bedrock module to inject.
- `@earendil-works/pi-coding-agent`, run modes and CLI: `InteractiveMode`, `RpcClient`, `main`, `runPrintMode`, `runRpcMode`, `resolveModelScopeWithDiagnostics`.
- `@earendil-works/pi-coding-agent`, sessions and extensions: `AgentSession` and `AgentSessionRuntime` as constructors, `createAgentSessionFromServices`, `createAgentSessionRuntime`, `createAgentSessionServices`, `ExtensionRunner`, `discoverAndLoadExtensions`.
- `InteractiveMode.prototype` exposes `showPackageUpdateNotification` and `setExtensionWidget` so `@bismawy/pi-arnative` can wrap them at load time. Calling either original throws `ERR_PI_UNSUPPORTED`. The Rust UI does not call the wrappers.
- `AgentSession.prototype` has the 50 public methods of upstream v1.6.0 `AgentSession`, so extensions that read or wrap one, such as pi-subagents with `compact`, load. Each call throws `ERR_PI_UNSUPPORTED`. Sessions of pi-rust do not inherit from this class, so a method that an extension replaces there does not run.

Other limits of the exports that work:

- `pi.registerProvider(provider)` with an upstream `Provider` object registers it natively: its models, `auth.apiKey` (`resolve`, `check`, `login`), `auth.oauth` (`login`, `refresh` under the credential store lock, `toAuth`), `streamSimple`, `refreshModels` with the upstream context and `models-store.json` persistence, `filterModels`, `generateImages`, and `classify` (`extensions/native_provider.rs`, `agent_session/runtime_native.rs`). These differences remain:
  - pi-rust copies the model list at registration, after each refresh phase, and after each `publish`. Upstream calls `getModels()` on every read. Availability from `filterModels` updates at each auth check.
  - Only `streamSimple` is called; `stream`, `fetchDeferred`, and `cancelDeferred` are not. A `publish` after its refresh ended returns `false`.
  - A `models.json` `apiKey` or `headers` entry for the provider's id does not wrap its auth, and logins started from JavaScript get no `getDeviceId`.
  - An object without `getModels()` registers as a name and config provider.
- `createCodemodeExtension` and `createToolSearchExtension` register tools that run the native tools. `createMcpExtension` starts the native MCP on `session_start`; it has no `/mcp` command, takes no callback options (they throw `ERR_PI_UNSUPPORTED`), and its tools register natively, so a proxy over `pi.registerTool` does not see them. SDK child sessions emit `session_start` only from `bindExtensions`; without it, the MCP factory works in a child only as a `builtin: true` entry. `DefaultPackageManager`, `createExtensionRuntime`, `readStoredCredential`, and `resolveCliModel` run upstream semantics; see [SDK child session controls](sdk-child-session.md).
- `createAgentSession` makes a child session. It supports `cwd`, `agentDir`, `model`, `thinkingLevel`, `scopedModels`, tool names, `excludeTools`, `noTools`, `systemPrompt`, `resourceLoader`, and the `SessionManager`, `SettingsManager`, and `ModelRuntime` wrappers. SDK `customTools` run in the caller's host and win over extension and built-in tools of the same name. These options throw `ERR_PI_UNSUPPORTED`: a `modelRuntime` that is not from `ModelRuntime.create`, third-party session or settings managers, a custom `ResourceLoader` that is not a `DefaultResourceLoader` with skills, prompts, context files, or extensions, and `systemPrompt` together with a `DefaultResourceLoader`. A child session with a `DefaultResourceLoader` shares the loader and binds the extensions of its last `reload()`; without one, it loads no extensions. It uses the native runtime of its `modelRuntime`, or the runtime and auth of the host without one. The providers and virtual models of the loader's file extensions and factories register in that runtime when the session is created, not at `reload()`, and are removed when it is disposed. An invalid option throws before the session takes the reload.
- SDK child sessions support `streamingBehavior`, queue controls, session-long event subscriptions, and model and thinking controls. Model and thinking changes persist only with `{persist: true}`. `bindExtensions` emits `session_start` with the `sessionStartEvent` option. Eleven members are absent (`undefined`); see [SDK child session controls](sdk-child-session.md) for the member list and state/tool limits.
- Without a `DefaultResourceLoader`, `SDK.extensionsResult.runtime` throws `ERR_PI_UNSUPPORTED`.
- `ProjectTrustStore` uses upstream path, read, and write code with a private synchronous lock port. Unix and Windows QuickJS and Node fixtures cover its store, error, lock, and exit behavior. Signal cleanup, graceful-fs changes, and lock-map sharing with other host code remain open.
- `SessionManager.appendUsage` stores the usage JSON as given, `null` included, and returns a copy of the stored entry read back from Rust. Upstream returns the object it appended, so changes to the returned object do not reach the session, and for an `undefined` usage the copy has no `usage` key where the upstream object has one set to `undefined`.
- `SettingsManager` has the 139 upstream members, `fromStorage` with a custom storage, and the write queue that `flush` and `reload` wait for. Rust holds the layers that a child session shares (`host/sdk_settings.js`, `settings/sdk_*.rs`). Errors carry V8's `JSON.parse` text. Getters that return a stored object return it live, so a change to it changes the settings. The package also exports `InMemorySettingsStorage`. These differences remain:
  - A number that JSON allows but a double cannot hold, such as `1e400`, is a load error. Upstream reads it as `Infinity`. The same holds for a lone surrogate escape and for nesting deeper than 128 levels.
  - A child session queues its settings writes at once, and the drain callback writes them through the queue of the extension. A native child `reload` first writes the queued snapshots of a file or in-memory storage; with a custom storage it keeps the current layers, as Rust cannot call the storage.
  - An object inside a getter's new result object, such as `getRetrySettings().maxRetries` when settings hold an object there, is a copy.
  - Changes made from Rust to an aliased object reach a cached JavaScript object only after the next getter call.
  - The members follow upstream `35dfa757`, the commit of the oracle golden: upstream 88c6e00f7 replaced `getShowCacheMissNotices` and `setShowCacheMissNotices` with `getNotices` and `setNotice` and migrates `showCacheMissNotices` to `notices` on load. pi-rust's own settings do this, but the SDK class keeps the old members and does not migrate until the golden is regenerated.
- `DefaultResourceLoader` loads skills, prompt templates, themes, context files, and system prompts in Rust (`extensions/ops_sdk_resources.rs`), including `packages` settings, `extendResources`, project trust, and the theme color mode of the `terminal.trueColor` setting. Each override runs in upstream order, and the getters return the stored arrays and objects. These differences remain:
  - A settings manager that is not a pi-rust `SettingsManager`, and package sources and `builtin:` paths in `additionalExtensionPaths` throw `ERR_PI_UNSUPPORTED`.
  - Extension files load in a separate QuickJS extension host for each `reload()` (`ops_sdk_resources/extensions.rs`). `reload({ resolveProjectTrust })` and `loadProjectTrustExtensions` load the user, global, and CLI extensions first and reuse them after trust resolves. `extensionFactories` run in the host of the caller (`host/sdk_extensions.js`); the extension host loads a mirror of each factory that forwards handlers, tools, commands, and completions (`host/sdk_mirror.js`). Event data, handler results, and tool hook data must be JSON data; other values throw a `TypeError`. `pi.events` of the extension host reaches the `eventBus` of the loader asynchronously. Factories cannot call `pi.registerMcpServer`, `pi.unregisterMcpServer`, `pi.getMcpServers`, `pi.callMcpTool`, `pi.registerPendingNamespace`, or `pi.getPendingNamespaces`. Their providers and virtual models are kept apart from the ones of the caller's host, also under the same name, and their callbacks run in the caller's host.
  - One reload serves one child session, because an extension runner binds one session: a second `createAgentSession` throws `ERR_PI_UNSUPPORTED` until the next `reload()`. `ctx.reload()` in that session throws `ERR_PI_UNSUPPORTED`.
  - `getExtensions()` returns file extensions with `path`, `resolvedPath`, `sourceInfo`, `tools` (definitions without `execute`), `commands`, and `flags`. Their `handlers`, `shortcuts`, and renderers throw `ERR_PI_UNSUPPORTED`. `runtime` is the runtime of the factories. Its pending provider and virtual model registrations hold only theirs, because the ones of file extensions register when the child session is created. `extensionsOverride` can drop and reorder extensions; adding one throws `ERR_PI_UNSUPPORTED`.
  - Before `reload()`, `createAgentSession` loads the system prompts of the loader once; upstream uses the empty values.
  - An override must return objects of the upstream types; other values throw a `TypeError`. Skills keep the pi-rust fields `license`, `compatibility`, `metadata`, and `allowedTools`.
  - The theme color mode reads the process environment of pi-rust, so changes to `process.env` in JavaScript do not change it. `~` in settings paths uses the home directory of pi-rust.
- Each `ModelRuntime.create` makes a separate Rust runtime with its own models, credentials, and runtime keys. It works before a session binds, so during extension loading. It supports `authPath`, `modelsPath`, `modelsStorePath`, `catalogBaseUrl`, `allowModelNetwork`, `refreshOnCreate`, `modelRefreshTimeoutMs`, and `signal`. The model reads and type queries, auth status, `setRuntimeApiKey`, `removeRuntimeApiKey`, `listCredentials`, `refresh` with `allowNetwork`, `providers`, and `signal`, the API key and usage requests, `classify`, and `generateImages` work. `new ModelRegistry(runtime)` reads the same runtime. These differences remain:
  - `credentials`, `modelsStore`, and `modelsPath: null` throw `ERR_PI_UNSUPPORTED`, as do `registerProvider(name, config)`, virtual model registration, `getCompatibilityRequestConfig`, and `getPhysicalModel`. `registerProvider(provider)` with a `Provider` object, `unregisterProvider`, `getRegisteredNativeProvider`, `login`, and `logout` work. `getRegisteredProviderConfig` returns `undefined`. `stream` and `streamSimple` work only on the host runtime; a child session that uses a created runtime streams in Rust.
  - `refreshOnCreate: false` still restores cached catalogs offline. `getError` keeps the error from `create`. `getAllAvailable` and `getAvailableOfType` use the last auth check, and `getProviders` returns `{ id, name }`. A runtime is kept until the extension runtime ends.
- `createModels` and `createProvider` are upstream code. The providers of `@earendil-works/pi-ai/providers/all` read the Rust catalog and stream, classify, and generate images in Rust. Their API key auth resolves as the Rust resolver does, over the credential variables that `ctx.env` of upstream `ApiKeyAuth.resolve` returns. Google Vertex AI asks `ctx.fileExists` for its application default credentials file, as upstream does. Their API key `login` asks for one key. For Amazon Bedrock, Google Vertex AI, and Cloudflare, upstream asks for more values. OAuth `login`, `refresh`, and `toAuth` run the Rust flows.
- `ExtensionEditorComponent` uses the Rust editor runner. Print and RPC modes report an error because the editor needs a terminal.
- `builtinProviders()` returns the 42 upstream providers. `getBuiltinProviders()` also lists `cursor` and `google-antigravity`, which only pi-rust has.

## Removed upstream, still in pi-rust

Upstream `7472cda0d` (2026-10-12) deleted the experimental server stack: the client, protocol, and server packages and `pi experimental`. A decision on 2026-10-21 keeps these items in pi-rust on purpose as pi-rust extras:

- `pi-client`, `pi-protocol`, and `pi-server`
- the `pi experimental` commands (`server`, `client`, `durable`, `vacation`)
- the facets and services runtime in pi-chord that they use

The three crates are in `allowlist.json`. They get no upstream fixes from now on.

Upstream `92ab53602` removed the Chord state getters `Session.documentState()`, `Conversation.viewState()`, and `Harness.taskGraph()` with the `DocumentState` type. pi-durable keeps them because the experimental stack in pi-coding-agent reads conversations and the task graph through them. When a document is retired, its document state publishes `null`. When a new document is created at the same address, the state publishes the value of that document. A watch on an address works the same way.

## pi-rust extensions

pi-rust adds this behavior on purpose. Do not report these items as gaps in the parity review.

- Account model lists ([Account model lists](../../crates/pi-coding-agent/docs/providers.md#account-model-lists)). Each provider gets its list from one endpoint:
  - `openai-codex` from the Codex backend's `/codex/models`
  - `anthropic` from `/v1/models`
  - `github-copilot` from the Copilot `/models` endpoint
  - `openai` and `xai` from `/models`
  - `google` from the Gemini API `/models`
  - `cursor` from `AvailableModels`
  - `google-antigravity` from the `model` and `thought_level` selectors of the Antigravity ACP server
- Subscription providers `cursor` and `google-antigravity` with their logins and the APIs `cursor-agent` and `antigravity-acp` ([Subscription providers](../providers/subscription-providers.md)).
- Fast mode: `/fast`, `/fast status`, `--fast`, the `fastMode` setting, `compat.fastMode`, the ACP `fast_mode` option, RPC `set_fast_mode`, `fastMode` in `get_state`, and `fastModeAvailable` in `get_state` and `get_available_models` ([Fast mode](../../crates/pi-coding-agent/docs/providers.md#fast-mode-pi-rust-extension)).
- Built-in commands in RPC and ACP modes: RPC `prompt` runs `/usage`, `/context`, `/extensions`, `/fast`, `/reload`, `/session`, `/changelog`, `/export`, and `/name` without a model call, lists them in `get_commands`, sends a `command_output` record, and sets `agentInvoked` in the response. ACP mode runs the first five too and sends `config_option_update` on in-session model, thinking, and fast mode changes ([RPC mode](../../crates/pi-coding-agent/docs/rpc.md)).
- MCP server `lifecycle` (`eager` or `lazy`) in `mcp.json` and the tool cache in `mcp-cache/` ([MCP server lifecycle](../../crates/pi-coding-agent/docs/mcp.md)).
- Deferred context: the `contextExposure` setting, the skill frontmatter `exposure`, `contextEntries` in `resources_discover` results, and the context matches of `tool_search` ([Deferred context](../../crates/pi-coding-agent/docs/deferred-context.md)).
- Markdown export: if the output path ends in `.md`, `/export` and `pi --export` write Markdown ([Export](../../crates/pi-coding-agent/docs/commands.md#export)).
- The README section "Differences from upstream pi" lists the other additions: slash commands, CLI commands and flags, and settings. It also lists the bugs that pi-rust fixes and that are still open upstream. `allowlist.json` holds the matching parity report entries.

## Sonnet catalog label

The `Claude Sonnet 4.5 (latest)` name for `anthropic/claude-sonnet-4-5` comes from [models.dev](https://github.com/anomalyco/models.dev/blob/dev/models/anthropic/claude-sonnet-4-5.toml). Upstream Pi copies that name into its generated catalog, and `cargo xtask models` preserves it in Pi Rust. The model selector displays the catalog name; Pi Rust adds no `latest` suffix. The dated `claude-sonnet-4-5-20250929` entry is named `Claude Sonnet 4.5`. The external names are kept unchanged.

## ACP and provider integration work

- Paseo rejects exact MCP tool preapproval for generic ACP providers before it starts Pi. Its provider contract and ACP permission handler must match tools exactly. Pi's permission modes alone cannot resolve that host-side error. Pi sends the exact MCP server and tool names in `_meta.piAcp.mcp` of each permission request and accepts `_meta.piAcp.clientMcpExposure: "direct"`; a host adapter that matches grants is still missing ([ACP mode](../../crates/pi-coding-agent/docs/acp.md#tool-approval)).
- ACP `session/new` and `session/load` connect client-supplied stdio `mcpServers` for the session, with literal values that pi does not save. `http` and `sse` servers are rejected (`mcpCapabilities` is false), and a session reopened without `session/load` has no client servers ([ACP mode](../../crates/pi-coding-agent/docs/acp.md#mcp-servers-from-the-client)).
- ACP has no standard model icon field. Fast catalog variants get a lightning-bolt label. Each model reports `_meta.supportsFastMode`. Supported models get the **Fast mode** option in the `speed` category ([Fast mode](../../crates/pi-coding-agent/docs/providers.md#fast-mode-pi-rust-extension)).

## Platform

- On non-Linux Unix, QuickJS marks received IPC sockets close-on-exec before JavaScript sees them. A child spawned on another thread between receipt and that flag can still inherit the socket. Node's macOS `posix_spawn` path closes inherited descriptors.

- `pi experimental server` and `client` use Unix sockets. On Windows, they report that they need Unix.
- On Unix, the chord2 host manager gives a child its IPC channel as stdin. Upstream uses an extra file descriptor there. On Windows, the channel is a named pipe. On Windows, `kill_tree` ends only the child, as upstream does there.
- When pi-durable stops waiting for a local shell command's output (100 ms after the exit or the last chunk after it), it delivers queued chunks and any chunk the readers finish reading before they observe the stop signal. On Unix it also takes at most 64 KiB more per stream if readable without waiting. Windows pipes read on a blocking thread, so on Windows it starts no further read.
- After a timeout or cancel, a shell command ends although a process that the kill missed keeps printing. Upstream reads its output until it stops. The bash tool, `!` commands, pi-durable, and pi-env-daemon do this.
- This Rust tree has no Durable Objects or workerd runtime target. `sqlite_cloudflare.rs` checks the Durable Object SQLite driver's contract, including the `SELECT changes()` count of `run_counted`, on a stand-in adapter over the bundled SQLite. Upstream's workerd tests (`test-workers/`) are not run.
