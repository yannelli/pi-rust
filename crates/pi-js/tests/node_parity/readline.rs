use serde_json::json;

const SCRIPT: &str = r##"
const readline = require('node:readline');
const rlp = require('node:readline/promises');
const { PassThrough, Writable } = require('node:stream');
const { promisify } = require('node:util');
const fs = require('node:fs');
const tick = () => new Promise((r) => setImmediate(r));
const sink = () => {
  const w = new Writable({ write(c, e, cb) { w.data += c; cb(); } });
  w.data = '';
  return w;
};
const terminal = (Ctor) => {
  const input = new PassThrough();
  return [input, new Ctor({ input, output: sink(), terminal: true })];
};
const shape = (e) => [e.constructor.name, Object.keys(e), e.name, e.code, e.message, 'cause' in e, e instanceof Error];
const out = {};

fs.writeFileSync('stage', 'latest');
{
  const [input, rl] = terminal(rlp.Interface);
  const seen = [];
  rl.question('a? ').then((v) => seen.push(['a', v]), (e) => seen.push(['a', e.message]));
  rl.question('b? ').then((v) => seen.push(['b', v]), (e) => seen.push(['b', e.message]));
  input.write('\x03');
  await tick();
  out.ctrlCRejectsLatestQuestion = [seen, rl.closed];
}

fs.writeFileSync('stage', 'keep');
{
  const [input, rl] = terminal(rlp.Interface);
  const seen = [];
  rl.on('line', (l) => seen.push('line:' + l));
  rl.question('q? ').catch((e) => seen.push(e.message));
  input.write('\x04');
  await tick();
  rl.write('late\r');
  const [input2, rl2] = terminal(rlp.Interface);
  const ac = new AbortController();
  rl2.question('q? ', { signal: ac.signal }).catch((e) => seen.push(e.message));
  input2.write('\x03');
  await tick();
  const mark = rl2.output.data.length;
  ac.abort();
  await tick();
  out.ctrlDKeepsQuestionState = [seen, JSON.stringify(rl2.output.data.slice(mark))];
}

fs.writeFileSync('stage', 'abort');
{
  const errors = [];
  const [input, rl] = terminal(rlp.Interface);
  rl.question('x').catch((e) => errors.push(shape(e)));
  input.write('\x03');
  const rl2 = rlp.createInterface({ input: new PassThrough() });
  await rl2.question('x', { signal: { aborted: true } }).catch((e) => errors.push(shape(e)));
  await rl2.question('x', { signal: AbortSignal.abort() }).catch((e) => errors.push(shape(e)));
  const rl3 = readline.createInterface({ input: new PassThrough() });
  await promisify(rl3.question).bind(rl3)('x', { signal: AbortSignal.abort() }).catch((e) => errors.push(shape(e)));
  rl2.close();
  rl3.close();
  out.abortErrorShape = errors;
}

fs.writeFileSync('stage', 'iterator');
{
  const input = new PassThrough();
  const rl = readline.createInterface({ input });
  const it = rl[Symbol.asyncIterator]();
  const AsyncIteratorPrototype = Object.getPrototypeOf(Object.getPrototypeOf(async function* () {}).prototype);
  input.write('a\nb\n');
  const mark = it[Symbol.for('nodejs.watermarkData')];
  const before = mark && { size: mark.size, low: mark.low, high: mark.high, isPaused: mark.isPaused };
  await it.next();
  out.lineIteratorShape = [Object.getPrototypeOf(it) === AsyncIteratorPrototype, before, mark && mark.size];
  rl.close();
}

return out;
"##;

#[tokio::test]
async fn readline_question_abort_and_iterator_match_node() {
    super::check(
        SCRIPT,
        json!({
            "ctrlCRejectsLatestQuestion": [[["b", "Aborted with Ctrl+C"]], true],
            "ctrlDKeepsQuestionState": [["Aborted with Ctrl+D", "Aborted with Ctrl+C"], "\"\\r\\n\""],
            "abortErrorShape": [
                ["AbortError", ["code", "name"], "AbortError", "ABORT_ERR", "Aborted with Ctrl+C", false, true],
                ["AbortError", ["code", "name"], "AbortError", "ABORT_ERR", "The operation was aborted", true, true],
                ["AbortError", ["code", "name"], "AbortError", "ABORT_ERR", "The operation was aborted", true, true],
                ["AbortError", ["code", "name"], "AbortError", "ABORT_ERR", "The operation was aborted", true, true]
            ],
            "lineIteratorShape": [true, {"size": 2, "low": 1, "high": 1024, "isPaused": false}, 1]
        }),
    )
    .await;
}
