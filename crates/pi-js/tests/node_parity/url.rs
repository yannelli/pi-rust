use serde_json::json;

const SCRIPT: &str = r##"
const url = require('node:url');
const fail = (fn) => {
  try {
    return fn();
  } catch (error) {
    return [error.name, error.code ?? null, error.message];
  }
};
const params = new URLSearchParams('a=1&b=2');
const live = new URLSearchParams('a=1&b=2&c=3&d=4');
const seen = [];
for (const key of live.keys()) {
  seen.push(key);
  live.delete(key);
}
const walked = new URLSearchParams('a=1&b=2');
const visits = [];
walked.forEach((value, key) => {
  visits.push(key);
  if (key === 'a') walked.append('c', '3');
  if (key === 'b') walked.delete('a');
});
const wide = new URLSearchParams([['\uD800', 'x\uDC00']]);
wide.append('k\uDFFF', 'v');
const extended = Object.assign(new URL('http://u:p%20w@[::1]:81/x?y#z'), { agent: 'A' });
const httpOptions = url.urlToHttpOptions(extended);
return {
  searchParamsArgumentValidation: [
    fail(() => params.append('a')),
    fail(() => params.set('a')),
    fail(() => params.get()),
    fail(() => params.getAll()),
    fail(() => params.has()),
    fail(() => params.delete()),
    fail(() => params.forEach(1)),
    params.toString(),
  ],
  searchParamsInitValidation: [
    fail(() => new URLSearchParams({ [Symbol.iterator]: 1 })),
    fail(() => new URLSearchParams(['ab'])),
    fail(() => new URLSearchParams([null])),
    new URLSearchParams([new Set(['a', 'b'])]).toString(),
  ],
  searchParamsWellFormedStrings: [
    wide.get('\uFFFD'),
    wide.has('k\uFFFD'),
    [...wide.keys()],
    wide.toString(),
    new URLSearchParams({ a: '1', '\uD800': 'x', '\uDBFF': 'y' }).toString(),
  ],
  searchParamsLiveIteration: [
    seen,
    live.toString(),
    visits,
    walked.toString(),
    Object.prototype.toString.call(live.entries()),
  ],
  fileURLToPathValidation: [
    fail(() => url.fileURLToPath('not a url')),
    fail(() => url.fileURLToPath(url.parse('file:///a'))),
    fail(() => url.fileURLToPath({ href: 'x', protocol: 'file:', hostname: '', pathname: '/q%20r' }, { windows: false })),
    fail(() => url.fileURLToPath('file://host/a', { windows: false }))[1],
    fail(() => url.fileURLToPath('file:///a%2fb', { windows: false })),
    fail(() => url.fileURLToPath('file://localhost/a/%E2%82%AC%5C', { windows: false })),
    fail(() => url.fileURLToPath('file:///C:/a/b%20c', { windows: true })),
    fail(() => url.fileURLToPath('file://srv/share/x', { windows: true })),
    fail(() => url.fileURLToPath('file:///a/b', { windows: true })),
    fail(() => url.fileURLToPath('file:///C:/a%5Cb', { windows: true })),
  ],
  pathToFileURLValidation: [fail(() => url.pathToFileURL(5)), fail(() => url.pathToFileURL(null))],
  urlToHttpOptionsShape: [
    Object.getPrototypeOf(httpOptions) === null,
    httpOptions.agent,
    httpOptions.auth,
    httpOptions.hostname,
    httpOptions.port,
    fail(() => url.urlToHttpOptions(null)),
    fail(() => url.urlToHttpOptions('http://x')),
  ],
  urlFormatArguments: [
    fail(() => url.format(5)),
    fail(() => url.format(null)),
    fail(() => url.format(new URL('http://a/'), 'x')),
    fail(() => url.format(new URL('http://a/'), [])),
    url.format(new URL('http://u:p@a/b?c#d'), { auth: 0, search: null, fragment: '' }),
    url.format(new URL('http://u:p@a/b?c#d'), { auth: 'yes', search: undefined }),
  ],
};
"##;

#[tokio::test]
async fn url_helpers_and_search_params_match_node() {
    super::check(
        SCRIPT,
        json!({
            "searchParamsArgumentValidation": [
                [
                    "TypeError",
                    "ERR_MISSING_ARGS",
                    "The \"name\" and \"value\" arguments must be specified"
                ],
                [
                    "TypeError",
                    "ERR_MISSING_ARGS",
                    "The \"name\" and \"value\" arguments must be specified"
                ],
                [
                    "TypeError",
                    "ERR_MISSING_ARGS",
                    "The \"name\" argument must be specified"
                ],
                [
                    "TypeError",
                    "ERR_MISSING_ARGS",
                    "The \"name\" argument must be specified"
                ],
                [
                    "TypeError",
                    "ERR_MISSING_ARGS",
                    "The \"name\" argument must be specified"
                ],
                [
                    "TypeError",
                    "ERR_MISSING_ARGS",
                    "The \"name\" argument must be specified"
                ],
                [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"callback\" argument must be of type function. Received type number (1)"
                ],
                "a=1&b=2"
            ],
            "searchParamsInitValidation": [
                [
                    "TypeError",
                    "ERR_ARG_NOT_ITERABLE",
                    "Query pairs must be iterable"
                ],
                [
                    "TypeError",
                    "ERR_INVALID_TUPLE",
                    "Each query pair must be an iterable [name, value] tuple"
                ],
                [
                    "TypeError",
                    "ERR_INVALID_TUPLE",
                    "Each query pair must be an iterable [name, value] tuple"
                ],
                "a=b"
            ],
            "searchParamsWellFormedStrings": [
                "x\u{fffd}",
                true,
                [
                    "\u{fffd}",
                    "k\u{fffd}"
                ],
                "%EF%BF%BD=x%EF%BF%BD&k%EF%BF%BD=v",
                "a=1&%EF%BF%BD=y"
            ],
            "searchParamsLiveIteration": [
                [
                    "a",
                    "c"
                ],
                "b=2&d=4",
                [
                    "a",
                    "b"
                ],
                "b=2&c=3",
                "[object URLSearchParams Iterator]"
            ],
            "fileURLToPathValidation": [
                [
                    "TypeError",
                    "ERR_INVALID_URL",
                    "Invalid URL"
                ],
                [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"path\" argument must be of type string or an instance of URL. Received an instance of Url"
                ],
                "/q r",
                "ERR_INVALID_FILE_URL_HOST",
                [
                    "TypeError",
                    "ERR_INVALID_FILE_URL_PATH",
                    "File URL path must not include encoded / characters"
                ],
                "/a/\u{20ac}\\",
                "C:\\a\\b c",
                "\\\\srv\\share\\x",
                [
                    "TypeError",
                    "ERR_INVALID_FILE_URL_PATH",
                    "File URL path must be absolute"
                ],
                [
                    "TypeError",
                    "ERR_INVALID_FILE_URL_PATH",
                    "File URL path must not include encoded \\ or / characters"
                ]
            ],
            "pathToFileURLValidation": [
                [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"path\" argument must be of type string. Received type number (5)"
                ],
                [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"path\" argument must be of type string. Received null"
                ]
            ],
            "urlToHttpOptionsShape": [
                true,
                "A",
                "u:p w",
                "::1",
                81,
                [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"url\" argument must be of type object. Received null"
                ],
                [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"url\" argument must be of type object. Received type string ('http://x')"
                ]
            ],
            "urlFormatArguments": [
                [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"urlObject\" argument must be one of type object or string. Received type number (5)"
                ],
                [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"urlObject\" argument must be one of type object or string. Received null"
                ],
                [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"options\" argument must be of type object. Received type string ('x')"
                ],
                [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"options\" argument must be of type object. Received an instance of Array"
                ],
                "http://a/b?c",
                "http://u:p@a/b?c#d"
            ]
        }),
    )
    .await;
}
