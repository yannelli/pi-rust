use serde_json::json;

const SCRIPT: &str = r##"
const error = fn => {
  try { fn(); return null; } catch (e) { return [e.name, e.message]; }
};
const read = async fn => {
  try { return await fn(); } catch (e) { return [e.name, e.message]; }
};
const headers = new Headers([['Cookie', 'a=1'], ['cookie', 'b=2'], ['X', 'one'], ['x', 'two']]);
const cookieSeparator = [headers.get('COOKIE'), [...headers]];
const invalidHeaderReplacement = [error(() => headers.set('x', 'a\nb')), error(() => headers.set('x', 'a\0b')), headers.get('x')];

const form = new FormData();
form.append('saved', 'original');
const filenameOverload = [error(() => form.append('bad', 'text', 'a.txt')),
  error(() => form.set('saved', 'text', undefined)), [...form]];
const file = new File(['abc'], 'old.txt', { type: 'text/plain', lastModified: 123 });
form.append('file', file, 'new.txt');
form.set('other', file, undefined);
const renamedFiles = ['file', 'other'].map(key => {
  const value = form.get(key);
  return [value.name, value.type, value.size, value.lastModified === file.lastModified];
});

const fields = new FormData();
fields.append('a\rb\nc\r\nd', 'value');
const multipartFieldNames = [...await new Response(fields).formData()];
const raw = '--part;end\r\nContent-Disposition: form-data; name="item"\r\n\r\nabc\r\n--part;end--\r\n';
const response = new Response(raw, { headers: { 'content-type': 'multipart/form-data; boundary="part;end"' } });
const quotedBoundary = await read(async () => [...await response.formData()]);

const empty = new Response();
const nullBodyReads = [await empty.text(), empty.bodyUsed, await read(async () => (await empty.bytes()).length), empty.bodyUsed];
const locked = new Response('available');
const reader = locked.body.getReader();
const lockedBodyReads = [await read(() => locked.text()), locked.bodyUsed];
reader.releaseLock();
lockedBodyReads.push(await read(() => locked.text()), locked.bodyUsed);
return { cookieSeparator, invalidHeaderReplacement, filenameOverload, renamedFiles,
  multipartFieldNames, quotedBoundary, nullBodyReads, lockedBodyReads };
"##;

#[tokio::test]
async fn headers_form_data_and_body_reads_match_node() {
    super::check(
        SCRIPT,
        json!({
            "cookieSeparator": ["a=1; b=2", [["cookie", "a=1; b=2"], ["x", "one, two"]]],
            "invalidHeaderReplacement": [
                ["TypeError", "Headers.set: \"a\nb\" is an invalid header value."],
                ["TypeError", "Headers.set: \"a\0b\" is an invalid header value."],
                "one, two"
            ],
            "filenameOverload": [
                ["TypeError", "Failed to execute 'append' on 'FormData': parameter 2 is not of type 'Blob'"],
                ["TypeError", "Failed to execute 'set' on 'FormData': parameter 2 is not of type 'Blob'"],
                [["saved", "original"]]
            ],
            "renamedFiles": [["new.txt", "text/plain", 3, true], ["undefined", "text/plain", 3, true]],
            "multipartFieldNames": [["a\r\nb\r\nc\r\nd", "value"]],
            "quotedBoundary": [["item", "abc"]],
            "nullBodyReads": ["", false, 0, false],
            "lockedBodyReads": [["TypeError", "Body is unusable: Body has already been read"], false, "available", true]
        }),
    )
    .await;
}
