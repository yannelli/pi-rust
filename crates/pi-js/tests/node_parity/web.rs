use serde_json::json;

const SCRIPT: &str = r##"
const err = (f) => {
  try {
    return f();
  } catch (e) {
    return [e.name, e.code, e.message];
  }
};
const target = new EventTarget();
const nullOptions = err(() => {
  let handled = 0;
  target.addEventListener('y', {});
  target.addEventListener('y', () => handled++, null);
  target.dispatchEvent(new Event('y'));
  return handled;
});
const listenerValidation = [
  err(() => target.addEventListener('x')),
  err(() => target.removeEventListener()),
  err(() => target.addEventListener('x', 5)),
  err(() => target.addEventListener('x', () => {}, 5)),
  err(() => target.addEventListener('x', () => {}, { signal: null })),
  nullOptions,
];
const eventOptions = [
  err(() => new Event()),
  err(() => new Event('x', [])),
  err(() => new Event('x', null).type),
  err(() => new CustomEvent('x', null).detail),
  err(() => new TextDecoder('utf-8', null).fatal),
  err(() => new TextDecoder('utf-8', 5)),
];
const recursive = new Event('r');
let recursion;
target.addEventListener('r', () => {
  recursion = err(() => target.dispatchEvent(recursive));
});
target.dispatchEvent(recursive);
const dispatchEventErrors = [err(() => target.dispatchEvent()), err(() => target.dispatchEvent({ type: 'x' })), recursion];
const passive = new Event('p', { cancelable: true });
const seen = [];
target.addEventListener('p', (e) => e.preventDefault(), { passive: true });
target.addEventListener('p', (e) => seen.push(e.defaultPrevented));
seen.push(target.dispatchEvent(passive));
const stopped = new Event('s');
let calls = 0;
target.addEventListener('s', (e) => {
  calls++;
  e.stopImmediatePropagation();
});
target.dispatchEvent(stopped);
target.dispatchEvent(stopped);
const early = new Event('s');
early.stopImmediatePropagation();
target.dispatchEvent(early);
const controller = new AbortController();
const any = AbortSignal.any([controller.signal]);
const nested = AbortSignal.any([any]);
const order = [];
nested.addEventListener('abort', () => order.push('nested'));
any.addEventListener('abort', () => order.push(['any', nested.aborted]));
controller.signal.addEventListener('abort', () => order.push(['source', any.aborted, nested.reason]));
controller.abort('why');
const bytes = (...list) => Uint8Array.from(list);
const utf16 = new TextDecoder('utf-16le');
const fatal16 = new TextDecoder('utf-16le', { fatal: true });
return {
  listenerValidation,
  eventOptions,
  dispatchEventErrors,
  passiveListenerIgnoresPreventDefault: [seen, passive.defaultPrevented],
  stopImmediatePropagationSkipsListeners: calls,
  abortSignalAnyAbortOrder: [order, err(() => AbortSignal.any([1])), err(() => AbortSignal.any('ab'))],
  windows1252Decoding: [
    new TextDecoder('latin1').decode(bytes(0x80, 0x93, 0xe9, 0x94, 0x9f)),
    new TextDecoder('windows-1252').decode(bytes(0x8a, 0x99, 0x41)),
  ],
  utf16leDecoding: [
    new TextDecoder('utf-16le').decode(bytes(0x41, 0, 0x42)),
    utf16.decode(bytes(0x3d, 0xd8), { stream: true }),
    utf16.decode(bytes(0, 0xde, 0x41), { stream: true }),
    utf16.decode(),
    err(() => fatal16.decode(bytes(0, 0xdc))),
    err(() => fatal16.decode(bytes(0x3d, 0xd8, 0, 0xde))),
  ],
};
"##;

#[tokio::test]
async fn web_event_target_abort_and_text_decoder_match_node() {
    super::check(
        SCRIPT,
        json!({
            "listenerValidation": [
                ["TypeError", "ERR_MISSING_ARGS", "The \"type\" and \"listener\" arguments must be specified"],
                ["TypeError", "ERR_MISSING_ARGS", "The \"type\" and \"listener\" arguments must be specified"],
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"listener\" argument must be an instance of EventListener. Received type number (5)"],
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"options\" argument must be of type object. Received type number (5)"],
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"options.signal\" property must be an instance of AbortSignal. Received null"],
                1
            ],
            "eventOptions": [
                ["TypeError", "ERR_MISSING_ARGS", "The \"type\" argument must be specified"],
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"options\" argument must be of type object. Received an instance of Array"],
                "x",
                null,
                false,
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"options\" argument must be of type object. Received type number (5)"]
            ],
            "dispatchEventErrors": [
                ["TypeError", "ERR_MISSING_ARGS", "The \"event\" argument must be specified"],
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"event\" argument must be an instance of Event. Received an instance of Object"],
                ["Error", "ERR_EVENT_RECURSION", "The event \"r\" is already being dispatched"]
            ],
            "passiveListenerIgnoresPreventDefault": [[false, true], false],
            "stopImmediatePropagationSkipsListeners": 1,
            "abortSignalAnyAbortOrder": [
                [["source", true, "why"], ["any", true], "nested"],
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"signals[0]\" argument must be an instance of AbortSignal. Received type number (1)"],
                ["TypeError", "ERR_INVALID_ARG_TYPE", "Value can not be converted to sequence."]
            ],
            "windows1252Decoding": ["€“é”Ÿ", "Š™A"],
            "utf16leDecoding": [
                "A�",
                "",
                "😀",
                "�",
                ["TypeError", "ERR_ENCODING_INVALID_ENCODED_DATA", "The encoded data was not valid for encoding utf-16le"],
                "😀"
            ]
        }),
    )
    .await;
}
