// QuickJS asks for static dependencies synchronously. Prepare the graph before
// entering the linker, both in the importing runtime and in the loader thread.
const { fileURLToPath, pathToFileURL } = require("url");
const path = require("path");
const modules = native.modules;
const jobs = new Map();
let dispatch;
let preparedModule;
let active;

function toUrl(key) {
  return key && path.isAbsolute(key) ? pathToFileURL(key).href : key;
}

function filename(url) {
  if (url.startsWith("pi:virtual/")) return decodeURIComponent(url.slice(11));
  return url.startsWith("file:") ? fileURLToPath(url) : url;
}

function toKey(url) {
  return url.startsWith("file:") && /[?#]/.test(url) ? url : filename(url);
}

function requestId(name, attributes) {
  if (!attributes || !Object.keys(attributes).length) return JSON.stringify([name]);
  return JSON.stringify([name, Object.keys(attributes).sort().map(key => [key, attributes[key]])]);
}

function cacheAttributes({ type }) {
  return type == null || type === "javascript" ? undefined : { type };
}

// Node caches loads (including failures) by URL and import type.
function id(key, type) {
  return JSON.stringify([key, type ?? "javascript"]);
}

function resolve(specifier, parentURL, importAttributes) {
  return dispatch("resolve", { specifier, parentURL, importAttributes });
}

async function prepare(job, resolution) {
  const { key, attributes } = job;
  if (preparedModule(key, attributes, true)) return [];
  const result = job.result = await dispatch("load", resolution);
  if (result?.format === "commonjs" && key.startsWith("file:")) result.filename = fileURLToPath(key);
  if (result?.source == null || result.format === "commonjs" || result.format === "json") return [];
  return resolveEdges(job, resolution.url, result);
}

function resolveEdges(job, parentURL, result) {
  const imports = modules.moduleRequests(job.key, result.format, result.source);
  return imports.map(async item => {
    const name = typeof item === "string" ? item : item.specifier;
    const child = await resolve(name, parentURL, item.attributes ?? {});
    job.children.set(requestId(name, item.attributes), [toKey(child.url), cacheAttributes(child.importAttributes)]);
    return child;
  });
}

async function importWithHooks(specifier, parent, attributes = {}) {
  return evaluateGraph(await resolve(specifier, toUrl(parent), attributes));
}

// String entry points already have source. Hooks only see their dependencies.
function evaluateWithHooks(key, source = modules.registeredSource(key), evaluate) {
  return evaluateGraph({ url: toUrl(key), importAttributes: {} }, { source, evaluate });
}

async function evaluateGraph(root, entry) {
  const graph = new Map();
  async function visit(resolution) {
    const key = toKey(resolution.url);
    const attributes = resolution.importAttributes;
    const identity = id(key, attributes.type);
    if (graph.has(identity)) return;
    let job = jobs.get(identity);
    if (entry && resolution === root) {
      job = { key, children: new Map() };
      job.edges = !entry.evaluate && preparedModule(key, undefined, true)
        ? [] : resolveEdges(job, root.url, { format: "module", source: entry.source });
    } else if (!job) {
      job = { key, attributes: cacheAttributes(attributes), children: new Map() };
      jobs.set(identity, job);
      job.edges = prepare(job, resolution);
    }
    // Mark before awaiting: concurrent roots at opposite ends of a cycle
    // must never wait on one another's subgraphs.
    graph.set(identity, job);
    const edges = await job.edges;
    // A sibling's resolve hook may itself be waiting for this child's load.
    await Promise.all(edges.map(edge => edge.then(visit)));
    return job;
  }
  const rootJob = await visit(root);
  if (rootJob.evaluation) return rootJob.evaluation;
  const previous = active;
  try {
    active = graph;
    rootJob.evaluation = entry?.evaluate ? entry.evaluate() : preparedModule(rootJob.key, rootJob.attributes, false);
  } finally {
    active = previous;
  }
  const namespace = await rootJob.evaluation;
  // QuickJS owns the evaluated graph. Don't retain its source or dependency edges.
  for (const job of graph.values()) {
    job.result = undefined;
    job.children.clear();
    job.edges = [];
  }
  return namespace;
}

function install(send) {
  if (dispatch) return;
  preparedModule = modules.installImportHook((fulfill, reject, base, specifier, attributes) => {
    importWithHooks(specifier, base, attributes).then(fulfill, reject);
  }, (base, parentAttributes, name, attributes) => {
    const parent = active?.get(id(base, parentAttributes?.type));
    return parent?.children.get(requestId(name, attributes));
  });
  dispatch = send;
  internal.importWithHooks = importWithHooks;
  internal.evaluateWithHooks = evaluateWithHooks;
  internal.hookResolve = (name, base, type) => {
    if (active?.has(id(name, type))) return name;
    return modules.resolve(name, base, "import").key;
  };
  internal.hookLoad = (key, type) => active?.get(id(key, type))?.result;
  internal.hookPending = key => jobs.has(id(key)) && !preparedModule(key, undefined, true);
  modules.enableHooks(preparedModule.stackTypes);
}

module.exports = { install, importWithHooks, toUrl, filename };
