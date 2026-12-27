# Extension loaders

A user-installed package can name an enabled extension entry `*.loader.js` or `*.loader.ts` and export `loadExtensions(paths, { agentDir, flags })`. Its default export is still an ordinary extension factory. Project and temporary entries never act as loaders.

```js
export function loadExtensions(paths, { flags }) {
    if (!flags["use-stubs"]) return;
    return new Map(paths.filter(path => path.endsWith(".stub.ts")).map(path => [
        path, pi => pi.on("session_start", (_, ctx) => ctx.ui.notify(path))
    ]));
}

export default function (pi) {
    pi.registerFlag("use-stubs", { type: "boolean", description: "Load stubs" });
}
```

The hook may be async. It receives the remaining resolved file paths for this discovery pass, not inline extensions, loaders or native programs. Pi calls loaders in discovery order before prefetching those files. A later trust pass offers only new files. A reload starts a fresh runtime. `flags` contains raw extension CLI overrides before validation (or SDK flag values), not registered defaults.

Return a `Map` of offered paths to factories. The first valid factory wins. Pi skips the original import but still registers the factory in the file's original position with its original source information. Missing results and hook errors leave files available to other loaders and then normal import. A factory error uses the usual extension error path; pi does not run a second factory after side effects.
