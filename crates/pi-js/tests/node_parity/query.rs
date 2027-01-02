use serde_json::json;

const SCRIPT: &str = r##"
const warnings = [];
const onWarning = (warning) => warnings.push(warning.code);
process.on('warning', onWarning);
require('node:punycode');
process.emitWarning('later', { code: 'X_LATER' });
await new Promise((resolve) => setImmediate(resolve));
process.off('warning', onWarning);

const qs = require('node:querystring');
const fail = (fn) => {
  try {
    return fn();
  } catch (error) {
    return [error.name, error.code ?? null, error.message];
  }
};
const hex = (buffer) => buffer.toString('hex');
const { escape, unescape } = qs;
let overridden;
try {
  qs.escape = (text) => `<${text}>`;
  qs.unescape = (text) => `[${text}]`;
  overridden = [qs.stringify({ a: 1, b: '' }), qs.parse('x=1&y+z=')];
} finally {
  qs.escape = escape;
  qs.unescape = unescape;
}
return {
  punycodeWarnsDuringRequire: warnings,
  falsySeparatorsUseDefaults: [
    qs.parse('a=1&b=2', '', null),
    qs.stringify({ a: 1, b: [2, 3] }, null, ''),
  ],
  maxKeysMustBeNumber: [
    qs.parse('a=1&b=2&c=3', null, null, { maxKeys: '1' }),
    qs.parse('a&&b&c', null, null, { maxKeys: 2 }),
  ],
  customDecoderPlusAndFallback: [
    qs.parse('a+b=c+d', null, null, { decodeURIComponent: (text) => `[${text}]` }),
    qs.parse('x=%E0%A4%A&y=%41', null, null, { decodeURIComponent }),
  ],
  escapeRejectsLoneSurrogate: [
    qs.escape('a\uD83D\uDE00 b'),
    fail(() => qs.escape('a\uD800')),
    fail(() => qs.stringify({ k: '\uD800' })),
  ],
  unescapeBufferKeepsBytes: [
    hex(qs.unescapeBuffer('%FF%41+b')),
    hex(qs.unescapeBuffer('%FF%41+b', true)),
    qs.unescape('%zz+%41', true),
  ],
  escapeAndUnescapeOverridable: overridden,
  surrogatePairsWithPercentDecode: [
    qs.unescape('\uD83D\uDE00%41'),
    qs.parse('k\uD83D\uDE00=\uD83D\uDE00%41'),
    new URLSearchParams('a=\uD83D\uDE00%41').get('a'),
  ],
};
"##;

#[tokio::test]
async fn querystring_and_punycode_match_node() {
    super::check(
        SCRIPT,
        json!({
            "punycodeWarnsDuringRequire": ["DEP0040", "X_LATER"],
            "falsySeparatorsUseDefaults": [{"a": "1", "b": "2"}, "a=1&b=2&b=3"],
            "maxKeysMustBeNumber": [{"a": "1", "b": "2", "c": "3"}, {"a": ""}],
            "customDecoderPlusAndFallback": [
                {"[a%20b]": "[c%20d]"},
                {"x": "\u{fffd}%A", "y": "A"}
            ],
            "escapeRejectsLoneSurrogate": [
                "a%F0%9F%98%80%20b",
                ["URIError", "ERR_INVALID_URI", "URI malformed"],
                ["URIError", "ERR_INVALID_URI", "URI malformed"]
            ],
            "unescapeBufferKeepsBytes": ["ff412b62", "ff412062", "%zz A"],
            "escapeAndUnescapeOverridable": ["<a>=<1>&<b>=<>", {"[x]": "[1]", "[y%20z]": ""}],
            "surrogatePairsWithPercentDecode": [
                "\u{1f600}A",
                {"k\u{1f600}": "\u{1f600}A"},
                "\u{1f600}A"
            ]
        }),
    )
    .await;
}
