// The performance timeline, as Node's internal/perf (usertiming, performance): the mark, measure,
// and resource buffers, and measure's start and end. It loads on the first mark, measure, entry
// query, observer, or resource entry; until then every buffer is empty. The errors load only to
// throw.
const { now, kSkipThrow, kDetail, markTimings, sortByStartTime, enqueue, cloneDetail, PerformanceMeasure, performance,
  lazyErrors } = require("internal/perf_timing");

let markEntryBuffer = [];
let measureEntryBuffer = [];
let resourceTimingBuffer = [];
let resourceTimingSecondaryBuffer = [];
let resourceTimingBufferSizeLimit = 250;
let resourceTimingBufferFullPending = false;
const kWarnSize = 1e6;
const warnedTypes = new Set();

function bufferUserTiming(entry) {
  const type = entry.entryType;
  const buffer = type === "mark" ? markEntryBuffer : measureEntryBuffer;
  buffer.push(entry);
  if (buffer.length > kWarnSize && !warnedTypes.has(type)) {
    warnedTypes.add(type);
    const warning = new Error(`Possible perf_hooks memory leak detected. ${buffer.length} ${type} entries added to ` +
      `the global performance entry buffer. Use performance.clear${type === "mark" ? "Marks" : "Measures"} to clear the buffer.`);
    Object.assign(warning, { name: "MaxPerformanceEntryBufferExceededWarning", entryType: type, count: buffer.length });
    process.emitWarning(warning);
  }
}

function dispatchBufferFull(type) {
  performance.dispatchEvent(new Event(type));
}

function bufferResourceTiming(entry) {
  if (resourceTimingBuffer.length < resourceTimingBufferSizeLimit && !resourceTimingBufferFullPending) {
    resourceTimingBuffer.push(entry);
    return;
  }
  if (!resourceTimingBufferFullPending) {
    resourceTimingBufferFullPending = true;
    setImmediate(() => {
      while (resourceTimingSecondaryBuffer.length > 0) {
        const before = resourceTimingSecondaryBuffer.length;
        dispatchBufferFull("resourcetimingbufferfull");
        const keep = Math.max(Math.min(resourceTimingBufferSizeLimit - resourceTimingBuffer.length,
          resourceTimingSecondaryBuffer.length), 0);
        const after = resourceTimingSecondaryBuffer.length - keep;
        for (let index = 0; index < keep; index++) resourceTimingBuffer.push(resourceTimingSecondaryBuffer[index]);
        if (before <= after) resourceTimingSecondaryBuffer = [];
      }
      resourceTimingBufferFullPending = false;
    });
  }
  resourceTimingSecondaryBuffer.push(entry);
}

function setResourceTimingBufferSize(maxSize) {
  resourceTimingBufferSizeLimit = Number(maxSize) >>> 0;
}

function clearEntriesFromBuffer(type, name) {
  const keep = (list) => (name === undefined ? [] : list.filter((entry) => entry.name !== name));
  if (type === "mark") markEntryBuffer = keep(markEntryBuffer);
  else if (type === "measure") measureEntryBuffer = keep(measureEntryBuffer);
  else if (type === "resource") resourceTimingBuffer = keep(resourceTimingBuffer);
}

function filterBufferMapByNameAndType(name, type) {
  let list;
  if (type === "mark") list = markEntryBuffer;
  else if (type === "measure") list = measureEntryBuffer;
  else if (type === "resource") list = resourceTimingBuffer;
  else if (type !== undefined) return [];
  else list = [...markEntryBuffer, ...measureEntryBuffer, ...resourceTimingBuffer];
  if (name !== undefined) list = list.filter((entry) => entry.name === name);
  else if (type !== undefined) list = list.slice();
  return list.sort(sortByStartTime);
}

const invalidTimestamp = (value) =>
  lazyErrors().codeError(TypeError, "ERR_PERFORMANCE_INVALID_TIMESTAMP", `${value} is not a valid timestamp`);
const invalidMeasure = (message) => lazyErrors().codeError(TypeError, "ERR_PERFORMANCE_MEASURE_INVALID_OPTIONS", message);

function getMark(name) {
  if (name === undefined) return;
  if (typeof name === "number") {
    if (name < 0) throw invalidTimestamp(name);
    return name;
  }
  name = `${name}`;
  const time = markTimings.get(name);
  if (time === undefined) throw new DOMException(`The "${name}" performance mark has not been set`, "SyntaxError");
  return time;
}

// Node's calculateStartDuration.
function startAndDuration(startOrOptions, endMark) {
  startOrOptions ??= 0;
  let start;
  let end;
  let duration;
  let optionsValid = false;
  if (typeof startOrOptions === "object") {
    ({ start, end, duration } = startOrOptions);
    optionsValid = start !== undefined || end !== undefined;
  }
  if (optionsValid) {
    if (endMark !== undefined) throw invalidMeasure("endMark must not be specified");
    if (start !== undefined && end !== undefined && duration !== undefined) {
      throw invalidMeasure("Must not have options.start, options.end, and options.duration specified");
    }
  }
  if (endMark !== undefined) end = getMark(endMark);
  else if (optionsValid && end !== undefined) end = getMark(end);
  else if (optionsValid && start !== undefined && duration !== undefined) end = getMark(start) + getMark(duration);
  else end = now();
  if (typeof startOrOptions === "string") start = getMark(startOrOptions);
  else if (optionsValid && start !== undefined) start = getMark(start);
  else if (optionsValid && duration !== undefined && end !== undefined) start = end - getMark(duration);
  else start = 0;
  return { start, duration: end - start };
}

function measure(name, startOrOptions, endMark) {
  if (typeof name !== "string") lazyErrors().validate.string(name, "name");
  const { start, duration } = startAndDuration(startOrOptions, endMark);
  const entry = new PerformanceMeasure(kSkipThrow, name, "measure", start, duration);
  entry[kDetail] = cloneDetail(startOrOptions?.detail);
  enqueue(entry);
  bufferUserTiming(entry);
  return entry;
}

module.exports = {
  bufferUserTiming,
  bufferResourceTiming,
  setResourceTimingBufferSize,
  clearEntriesFromBuffer,
  filterBufferMapByNameAndType,
  measure,
};

// Entries fetch made before this module loaded.
internal.perfTimelineLoaded = true;
const pendingResourceTimings = internal.pendingResourceTimings;
internal.pendingResourceTimings = undefined;
if (pendingResourceTimings !== undefined) require("internal/fetch_timing").record(pendingResourceTimings);
