use serde_json::json;

const SCRIPT: &str = r##"
const { Console } = require('node:console');
const { Writable } = require('node:stream');
const lines = [];
const stdout = new Writable({ write(chunk, enc, done) { lines.push(chunk.toString()); done(); } });
const take = () => lines.splice(0);
function failure(run) {
  try { run(); return null; }
  catch (e) { return [e.name, e.code || '', e.message]; }
}
const invalid = options => failure(() => new Console({ stdout, ...options }));
const writableStreams = [failure(() => new Console()), invalid({ stderr: null })];
const inspectOptions = [invalid({ colorMode: 'bad' }), invalid({ inspectOptions: [] }),
  invalid({ colorMode: false, inspectOptions: { colors: true } })];
const c = new Console({ stdout, colorMode: false, groupIndentation: 3 });
c.group('top'); c.groupCollapsed('inner'); c.warn('one\ntwo'); c.groupEnd(); c.log('end'); c.groupEnd();
const flat = new Console({ stdout, groupIndentation: 0 });
flat.group(); flat.log('flat'); flat.groupEnd();
const groupIndentation = [take(), invalid({ groupIndentation: 1001 })];
const broken = new Writable();
broken.write = () => { throw new Error('write failed'); };
const ignoreErrors = [failure(() => new Console(broken).log('a')),
  failure(() => new Console({ stdout: broken, ignoreErrors: false }).dir('b')),
  failure(() => new Console(stdout, broken, false).warn('c')), broken.listenerCount('error')];
const colored = new Console({ stdout, colorMode: true });
colored.group(); colored.dir({ n: 2 }, { compact: false }); colored.dir(3, { colors: false });
const dirOutput = take();
const warnings = [];
const emit = process.emitWarning;
try {
  process.emitWarning = message => warnings.push(message);
  c.count(7); c.count('7'); c.countReset('7'); c.count(7); c.countReset('missing');
} finally { process.emitWarning = emit; }
const countLabels = [take(), warnings];
function table(data, properties) {
  c.table(data, properties);
  return take()[0].split('\n').filter(row => row.startsWith('│'))
    .map(row => row.split('│').slice(1, -1).map(cell => cell.trim()));
}
const collectionTables = [table(new Map([['k', 4]])), table(new Set(['s', { x: 2 }]))];
const tableProperties = [table([{ x: 1 }, Object.create({ x: 2 }), 3], ['x', 'x']),
  failure(() => c.table([], 'x'))];
return { writableStreams, inspectOptions, groupIndentation, ignoreErrors, dirOutput,
  countLabels, collectionTables, tableProperties };
"##;

#[tokio::test]
async fn console_options_and_output_match_node() {
    super::check(
        SCRIPT,
        json!({
            "writableStreams": [
                ["TypeError", "ERR_CONSOLE_WRITABLE_STREAM", "Console expects a writable stream instance for stdout"],
                ["TypeError", "ERR_CONSOLE_WRITABLE_STREAM", "Console expects a writable stream instance for stderr"]
            ],
            "inspectOptions": [
                ["TypeError", "ERR_INVALID_ARG_VALUE", "The argument 'colorMode' must be one of: 'auto', true, false. Received 'bad'"],
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"options.inspectOptions\" property must be of type object. Received an instance of Array"],
                ["TypeError", "ERR_INCOMPATIBLE_OPTION_PAIR", "Option \"options.inspectOptions.color\" cannot be used in combination with option \"colorMode\""]
            ],
            "groupIndentation": [
                ["top\n", "   inner\n", "      one\n      two\n", "   end\n", "flat\n"],
                ["RangeError", "ERR_OUT_OF_RANGE", "The value of \"groupIndentation\" is out of range. It must be >= 0 && <= 1000. Received 1001"]
            ],
            "ignoreErrors": [null, ["Error", "", "write failed"], ["Error", "", "write failed"], 0],
            "dirOutput": ["  {\n    n: \u{1b}[33m2\u{1b}[39m\n  }\n", "  3\n"],
            "countLabels": [["7: 1\n", "7: 2\n", "7: 1\n"], ["Count for 'missing' does not exist"]],
            "collectionTables": [
                [["(iteration index)", "Key", "Values"], ["0", "'k'", "4"]],
                [["(iteration index)", "Values"], ["0", "'s'"], ["1", "{ x: 2 }"]]
            ],
            "tableProperties": [
                [["(index)", "x"], ["0", "1"], ["1", ""], ["2", ""]],
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"properties\" argument must be an instance of Array. Received type string ('x')"]
            ]
        }),
    )
    .await;
}
