// perf_hooks 'http2' entries: the session and stream statistics that Node's node_http2.cc keeps
// for every nghttp2 session and stream, reported when a stream or session is destroyed.
const nativeH2 = native.http2;
const kStats = Symbol("kHttp2Statistics");
const NS_PER_MS = 1e6;

function hrtime() {
  const [seconds, nanos] = native.process.hrtime();
  return seconds * 1e9 + nanos;
}

const observed = () => internal.perfObserverCounts?.http2 > 0;

// nghttp2's times are unsigned nanoseconds, so the offset of a time never set (0) wraps around.
const since = (start, time) => (time === 0 ? Number(2n ** 64n - BigInt(start)) : time - start) / NS_PER_MS;

function report(name, start, end, detail) {
  const startTime = start / NS_PER_MS;
  const duration = end / NS_PER_MS - startTime;
  setImmediate(() => {
    if (observed()) require("internal/perf_observers").observerCallback(name, "http2", startTime, duration, detail);
  });
}

function sessionStarted(session) {
  session[kStats] = { start: hrtime(), pingRtt: 0, streamCount: 0, maxConcurrentStreams: 0, streamAverageDuration: 0 };
}

// After the stream joins session._streams, as nghttp2 counts a stream when it is created.
function streamStarted(session, stream) {
  stream[kStats] = { start: hrtime(), end: 0, firstHeader: 0, firstByteSent: 0, sent: 0, received: 0 };
  const stats = session[kStats];
  stats.streamCount++;
  stats.maxConcurrentStreams = Math.max(stats.maxConcurrentStreams, session._streams.size);
}

function headerReceived(stream) {
  const stats = stream[kStats];
  if (stats && stats.firstHeader === 0) stats.firstHeader = hrtime();
}

// The stream's headers went without END_STREAM, so nghttp2 asks its data source for bytes.
function dataProvided(stream) {
  const stats = stream[kStats];
  if (stats && stats.firstByteSent === 0) stats.firstByteSent = hrtime();
}

function dataSent(stream, length) {
  if (stream[kStats]) stream[kStats].sent += length;
}

function dataReceived(stream, length) {
  if (stream[kStats]) stream[kStats].received += length;
}

function pinged(session, milliseconds) {
  session[kStats].pingRtt = Math.round(milliseconds * NS_PER_MS);
}

function streamDestroyed(stream) {
  const stats = stream[kStats];
  if (!stats || stats.end !== 0) return;
  const end = (stats.end = hrtime());
  const session = stream.session[kStats];
  // Node divides the last stream's duration by the stream count, in whole nanoseconds.
  session.streamAverageDuration = Math.floor((end - stats.start) / session.streamCount) / NS_PER_MS;
  if (!observed()) return;
  report("Http2Stream", stats.start, end, {
    bytesRead: stats.received,
    bytesWritten: stats.sent,
    id: stream.id ?? 0,
    // Node never records the first DATA byte received.
    timeToFirstByte: since(stats.start, 0),
    timeToFirstByteSent: since(stats.start, stats.firstByteSent),
    timeToFirstHeader: since(stats.start, stats.firstHeader),
  });
}

function sessionDestroyed(session, id) {
  const stats = session[kStats];
  if (!observed() || id === null) return;
  const [bytesWritten, bytesRead, framesReceived, framesSent] = nativeH2.stats(id);
  const { maxConcurrentStreams, pingRtt: pingRTT, streamAverageDuration, streamCount } = stats;
  const type = session.type === 0 ? "server" : "client";
  report("Http2Session", stats.start, hrtime(), {
    bytesWritten, bytesRead, framesReceived, framesSent, maxConcurrentStreams, pingRTT, streamAverageDuration, streamCount, type,
  });
}

module.exports = { sessionStarted, streamStarted, headerReceived, dataProvided, dataSent, dataReceived, pinged, streamDestroyed, sessionDestroyed };
