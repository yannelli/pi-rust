# Extension loaders

An installed user package can name an enabled extension entry `*.loader.js` or `*.loader.ts` and export `loadExtensions(paths, { agentDir, flags })`. Its default export stays an ordinary extension factory. Project and temporary entries never act as loaders.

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

The hook can be async. It gets the unclaimed resolved file paths of this discovery pass, excluding inline extensions, loaders, and native programs. Pi calls loaders in discovery order, before prefetching those files. A later trust pass offers only new files. A reload starts a fresh runtime. `flags` holds raw extension CLI overrides before validation (or SDK flag values), not registered defaults.

Return a `Map` of offered paths to factories. The first valid factory wins. Pi skips the import but registers the factory in the file's position with its source information. Files with no result or a hook error go to later loaders, then normal import. A factory error takes the usual extension error path; pi runs no second factory after side effects.
