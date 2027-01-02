use serde_json::json;

const SCRIPT: &str = r##"
const t = (f) => { try { return f(); } catch (e) { return [e.name, e.message]; } };
const warnings = [];
process.on('warning', (w) => warnings.push([w.name, w.code]));
const url = 'http://a/';
const out = {};
out.requestMethodValidation = [
  new Request(url, { method: 'patch' }).method,
  new Request(url, { method: 'options' }).method,
  t(() => new Request(url, { method: 'a b' })),
  t(() => new Request(url, { method: 'connecT' })),
  t(() => new Request(url, { method: 'TRACE', body: 'x' })),
];
out.requestInitOptionValidation = [
  t(() => new Request('/rel', { redirect: 'bogus', cache: 'x' })),
  t(() => new Request(url, { credentials: 'x' })),
  t(() => new Request(url, { redirect: 1 })),
  t(() => new Request(url, { mode: 'navigate' })),
  t(() => new Request(url, { cache: 'only-if-cached' })),
  new Request(url, { cache: 'only-if-cached', mode: 'same-origin' }).cache,
  t(() => new Request(url, { mode: 'no-cors', method: 'PUT' })),
];
out.requestUrlCredentials = t(() => new Request('http://u:p@a/'));
out.nullInitDictionary = [new Request(url, null).method, new Response('x', null).status];
const base = new Request(url, {
  credentials: 'include', mode: 'same-origin', cache: 'no-store', keepalive: true, redirect: 'manual',
});
const fields = (r) => [r.credentials, r.mode, r.cache, r.keepalive, r.redirect];
out.requestInheritsInputOptions = [
  fields(new Request(base)),
  fields(new Request(base, { method: 'POST' })),
  fields(new Request(base, { cache: 'reload' })),
];
out.responseNullBodyStatus = [
  t(() => new Response('x', { status: 204 })),
  t(() => new Response('', { status: 304 })),
  new Response(null, { status: 205 }).status,
  new Response(undefined, { status: 204 }).status,
  t(() => Response.json({}, { status: 204 })),
];
out.responseJsonUnserializable = [
  t(() => Response.json(undefined)),
  t(() => Response.json(() => 1)),
  await Response.json(null).text(),
];
const first = new Request(url, { method: 'POST', body: 'x' });
const second = new Request(first);
const moved = [first.bodyUsed, second.bodyUsed, await second.text()];
const touched = new Request(url, { method: 'POST', body: 'y' });
touched.body;
new Request(touched, { body: 'z' });
out.requestBodyTransfer = [
  moved,
  t(() => new Request(first).method),
  new Request(first, { body: 'w' }).method,
  touched.bodyUsed,
  t(() => new Request(new Request(url, { method: 'POST', body: 'x' }), { method: 'GET' })),
];
const locked = new Request(url, { method: 'POST', body: 'v' });
const reader = locked.body.getReader();
const lockedInput = [t(() => new Request(locked).method), locked.bodyUsed];
reader.releaseLock();
const proxied = new Request(locked);
lockedInput.push(locked.bodyUsed, locked.body.locked, proxied.body === locked.body);
lockedInput.push(await proxied.text());
out.requestBodyTransfer.push(lockedInput);
await new Promise((resolve) => setImmediate(resolve));
out.requestMethodValidation.push(warnings);
return out;
"##;

#[tokio::test]
async fn request_and_response_constructors_match_node() {
    super::check(
        SCRIPT,
        json!({
            "requestMethodValidation": [
                "patch",
                "OPTIONS",
                ["TypeError", "'a b' is not a valid HTTP method."],
                ["TypeError", "'connecT' HTTP method is unsupported."],
                ["TypeError", "'TRACE' HTTP method is unsupported."],
                [["Warning", "UNDICI-FETCH-patch"]]
            ],
            "requestInitOptionValidation": [
                ["TypeError", "Request constructor: x is not an accepted type. Expected one of default, no-store, reload, no-cache, force-cache, only-if-cached."],
                ["TypeError", "Request constructor: x is not an accepted type. Expected one of omit, same-origin, include."],
                ["TypeError", "Request constructor: 1 is not an accepted type. Expected one of follow, manual, error."],
                ["TypeError", "Request constructor: invalid request mode navigate."],
                ["TypeError", "'only-if-cached' can be set only with 'same-origin' mode"],
                "only-if-cached",
                ["TypeError", "'PUT is unsupported in no-cors mode."]
            ],
            "requestUrlCredentials": [
                "TypeError",
                "Request cannot be constructed from a URL that includes credentials: http://u:p@a/"
            ],
            "nullInitDictionary": ["GET", 200],
            "requestInheritsInputOptions": [
                ["include", "same-origin", "no-store", true, "manual"],
                ["include", "same-origin", "no-store", true, "manual"],
                ["include", "same-origin", "reload", true, "manual"]
            ],
            "responseNullBodyStatus": [
                ["TypeError", "Response constructor: Invalid response status code 204"],
                ["TypeError", "Response constructor: Invalid response status code 304"],
                205,
                204,
                ["TypeError", "Response constructor: Invalid response status code 204"]
            ],
            "responseJsonUnserializable": [
                ["TypeError", "Value is not JSON serializable"],
                ["TypeError", "Value is not JSON serializable"],
                "null"
            ],
            "requestBodyTransfer": [
                [true, false, "x"],
                ["TypeError", "Cannot construct a Request with a Request object that has already been used."],
                "POST",
                false,
                ["TypeError", "Request with GET/HEAD method cannot have body."],
                [
                    ["TypeError", "Cannot construct a Request with a Request object that has already been used."],
                    false, true, true, false, "v"
                ]
            ]
        }),
    )
    .await;
}
