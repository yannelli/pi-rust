//! Conversions between JavaScript values and Rust values and errors.

use std::cell::RefCell;
use std::rc::Rc;

use rquickjs::function::Opt;
use rquickjs::{Coerced, Constructor, Ctx, Function, Object, Persistent, Promise, TypedArray, Value};

use super::state::state;
use super::{JsHandle, JsRef};
use crate::error::JsError;
use crate::host::HostValue;
use crate::transpile::remap_stack;

const ERROR_CONSTRUCTORS: &[&str] =
    &["TypeError", "RangeError", "SyntaxError", "ReferenceError", "EvalError", "URIError"];

/// A JavaScript error object for a Rust error.
pub(crate) fn error_value<'js>(ctx: &Ctx<'js>, error: &JsError) -> rquickjs::Result<Value<'js>> {
    let constructor_name =
        if ERROR_CONSTRUCTORS.contains(&error.name.as_str()) { error.name.as_str() } else { "Error" };
    let constructor: Constructor = ctx.globals().get(constructor_name)?;
    let object: Object = constructor.construct((error.message.clone(),))?;
    if error.name != constructor_name && !error.name.is_empty() {
        object.set("name", error.name.clone())?;
    }
    if let Some(code) = &error.code {
        object.set("code", code.clone())?;
    }
    if let Some(stack) = &error.stack {
        object.set("stack", stack.clone())?;
    }
    for (key, value) in error.data.iter().flat_map(|data| data.iter()) {
        object.set(key.as_str(), from_json(ctx, value)?)?;
    }
    Ok(object.into_value())
}

/// Throw a Rust error into JavaScript.
pub(crate) fn throw(ctx: &Ctx<'_>, error: &JsError) -> rquickjs::Error {
    match error_value(ctx, error) {
        Ok(value) => ctx.throw(value),
        Err(failure) => failure,
    }
}

/// The JavaScript exception behind an rquickjs error, as a Rust error.
pub(crate) fn caught(ctx: &Ctx<'_>, error: rquickjs::Error) -> JsError {
    match error {
        rquickjs::Error::Exception => error_from_value(ctx, ctx.catch()),
        other => JsError::new(other.to_string()),
    }
}

fn string_property(object: &Object<'_>, key: &str) -> Option<String> {
    let value: Value = object.get(key).ok()?;
    if let Some(text) = value.as_string() {
        return text.to_string().ok();
    }
    value.as_number().map(|number| number.to_string())
}

fn frame_types<'js>(ctx: &Ctx<'js>, error: &Value<'js>) -> Option<Vec<Option<String>>> {
    let read = super::state::try_state()?.stack_types.borrow().clone()?;
    let read = read.restore(ctx).ok()?;
    match read.call((error.clone(),)) {
        Ok(types) => types,
        Err(rquickjs::Error::Exception) => {
            // A secondary failure at the stack limit must not replace the original exception.
            ctx.catch();
            None
        }
        Err(_) => None,
    }
}

pub(crate) fn remap_error_stack<'js>(ctx: &Ctx<'js>, error: &Value<'js>, stack: &str) -> String {
    match frame_types(ctx, error) {
        Some(types) => crate::transpile::sourcemap::remap_typed_stack(stack, &types),
        None => remap_stack(stack),
    }
}

/// Read a thrown value: `name`, `message`, remapped `stack`, `code`, and other own properties.
pub(crate) fn error_from_value<'js>(ctx: &Ctx<'js>, value: Value<'js>) -> JsError {
    let Some(object) = value.as_object().filter(|_| !value.is_function()) else {
        let message = value.get::<Coerced<String>>().map(|text| text.0).unwrap_or_default();
        return JsError::with_name("", message);
    };
    let mut error = JsError::with_name(
        string_property(object, "name").unwrap_or_else(|| "Error".into()),
        string_property(object, "message").unwrap_or_default(),
    );
    error.stack = string_property(object, "stack")
        .map(|stack| remap_error_stack(ctx, &value, &stack))
        .filter(|stack| !stack.is_empty());
    error.code = string_property(object, "code");
    // When JSON.stringify fails, its exception is dropped unread: reading it could fail the same
    // way (as every call does after process.exit) and recurse.
    let json = match ctx.json_stringify(value.clone()) {
        Ok(Some(text)) => text.to_string().ok().and_then(|text| serde_json::from_str(&text).ok()),
        Ok(None) => None,
        Err(_) => {
            ctx.catch();
            None
        }
    };
    if let Some(serde_json::Value::Object(mut data)) = json {
        for key in ["name", "message", "stack", "code"] {
            data.remove(key);
        }
        if !data.is_empty() {
            error.data = Some(Box::new(data));
        }
    }
    error
}

pub(crate) fn to_json<'js>(ctx: &Ctx<'js>, value: Value<'js>) -> Result<serde_json::Value, JsError> {
    match ctx.json_stringify(value) {
        Ok(Some(text)) => {
            let text = text.to_string().map_err(|error| caught(ctx, error))?;
            Ok(serde_json::from_str(&text)?)
        }
        Ok(None) => Ok(serde_json::Value::Null),
        Err(error) => Err(caught(ctx, error)),
    }
}

pub(crate) fn from_json<'js>(ctx: &Ctx<'js>, value: &serde_json::Value) -> rquickjs::Result<Value<'js>> {
    match value {
        serde_json::Value::Null => Ok(Value::new_null(ctx.clone())),
        serde_json::Value::Bool(flag) => Ok(Value::new_bool(ctx.clone(), *flag)),
        serde_json::Value::String(text) => rquickjs::String::from_str(ctx.clone(), text).map(|text| text.into_value()),
        // What `JSON.parse` makes of the number's text: an int when it fits one, a double otherwise.
        serde_json::Value::Number(number) => {
            match (number.as_i64().and_then(|int| i32::try_from(int).ok()), number.as_f64()) {
                (Some(int), _) => Ok(Value::new_int(ctx.clone(), int)),
                (None, Some(float)) => Ok(Value::new_float(ctx.clone(), float)),
                (None, None) => ctx.json_parse(number.to_string()),
            }
        }
        other => ctx.json_parse(other.to_string()),
    }
}

/// The JSON of a primitive as `JSON.stringify` and `serde_json` together would make it, without
/// either: most values crossing to the host are strings, numbers, and flags. `None` for the rest.
fn primitive_json(value: &Value<'_>) -> Option<serde_json::Value> {
    if value.is_null() {
        return Some(serde_json::Value::Null);
    }
    if let Some(flag) = value.as_bool() {
        return Some(serde_json::Value::Bool(flag));
    }
    if let Some(int) = value.as_int() {
        return Some(serde_json::Value::from(int));
    }
    if let Some(float) = value.as_float() {
        return number_json(float);
    }
    // A string with a lone surrogate is not UTF-8; the slow path reports it as before.
    value.as_string()?.to_string().ok().map(serde_json::Value::String)
}

/// A double as `serde_json` parses `JSON.stringify`'s text of it: `null` when not finite, an
/// integer when the text has no fraction or exponent, a double otherwise. `None` for integers
/// beyond 2^53, whose text JavaScript rounds to its shortest digits and pads with zeros.
fn number_json(number: f64) -> Option<serde_json::Value> {
    const SAFE: f64 = 9_007_199_254_740_992.0;
    if !number.is_finite() {
        return Some(serde_json::Value::Null);
    }
    if number.fract() != 0.0 || number.abs() >= 1e21 {
        return serde_json::Number::from_f64(number).map(serde_json::Value::Number);
    }
    // `-0` prints as `0`.
    match number {
        _ if number.abs() > SAFE => None,
        _ if number >= 0.0 => Some(serde_json::Value::from(number as u64)),
        _ => Some(serde_json::Value::from(number as i64)),
    }
}

/// Bytes from a JavaScript string whose characters are all below 256.
pub(crate) fn latin1_to_bytes(text: &str) -> Vec<u8> {
    text.chars().map(|character| character as u32 as u8).collect()
}

pub(crate) fn bytes_to_js<'js>(ctx: &Ctx<'js>, bytes: Vec<u8>) -> rquickjs::Result<Value<'js>> {
    TypedArray::<u8>::new(ctx.clone(), bytes).map(|array| array.into_value())
}

/// A copy of a typed array's bytes; empty when its buffer is detached.
#[allow(unsafe_code)]
pub(crate) fn bytes_of(array: &TypedArray<'_, u8>) -> Vec<u8> {
    // SAFETY: the slice is copied at once, before any JavaScript can run and detach it.
    unsafe { array.as_bytes() }.map(<[u8]>::to_vec).unwrap_or_default()
}

/// Bytes of a `Uint8Array`, other typed array, `DataView`, or `ArrayBuffer`; `None` otherwise.
pub(crate) fn js_bytes<'js>(ctx: &Ctx<'js>, value: &Value<'js>) -> rquickjs::Result<Option<Vec<u8>>> {
    if !value.is_object() {
        return Ok(None);
    }
    let to_latin1: Function = state().internal(ctx)?.get("bytesToLatin1")?;
    let text: Option<String> = to_latin1.call((value.clone(),))?;
    Ok(text.map(|text| latin1_to_bytes(&text)))
}

pub(crate) fn persist<'js>(ctx: &Ctx<'js>, value: Value<'js>) -> JsRef {
    let state = state();
    let id = state.next_id();
    state.refs.borrow_mut().insert(id, Persistent::save(ctx, value));
    JsRef::new(id, JsHandle::from_state(&state))
}

pub(crate) fn restore<'js>(ctx: &Ctx<'js>, reference: &JsRef) -> Result<Value<'js>, JsError> {
    let state = state();
    if !reference.handle().belongs_to(&state.shared) {
        return Err(JsError::new("JsRef belongs to another JavaScript runtime"));
    }
    let stored = state.refs.borrow().get(&reference.id()).cloned();
    let stored = stored.ok_or_else(|| JsError::new("JsRef was released"))?;
    stored.restore(ctx).map_err(|error| caught(ctx, error))
}

pub(crate) fn to_host<'js>(ctx: &Ctx<'js>, value: Value<'js>) -> Result<HostValue, JsError> {
    if value.is_undefined() {
        return Ok(HostValue::Undefined);
    }
    if let Some(json) = primitive_json(&value) {
        return Ok(HostValue::Json(json));
    }
    if value.is_function() {
        return Ok(HostValue::Ref(persist(ctx, value)));
    }
    if let Some(bytes) = js_bytes(ctx, &value).map_err(|error| caught(ctx, error))? {
        return Ok(HostValue::Bytes(bytes));
    }
    match ctx.json_stringify(value) {
        Ok(None) => Ok(HostValue::Undefined),
        Ok(Some(text)) => {
            let text = text.to_string().map_err(|error| caught(ctx, error))?;
            Ok(HostValue::Json(serde_json::from_str(&text)?))
        }
        Err(error) => Err(caught(ctx, error)),
    }
}

pub(crate) fn from_host<'js>(ctx: &Ctx<'js>, value: HostValue) -> Result<Value<'js>, JsError> {
    match value {
        HostValue::Undefined => Ok(Value::new_undefined(ctx.clone())),
        HostValue::Json(json) => from_json(ctx, &json).map_err(|error| caught(ctx, error)),
        HostValue::Bytes(bytes) => bytes_to_js(ctx, bytes).map_err(|error| caught(ctx, error)),
        HostValue::Ref(reference) => restore(ctx, &reference),
    }
}

type Settle = Box<dyn for<'a> FnOnce(&Ctx<'a>, Result<Value<'a>, JsError>)>;

/// Pin a closure to the higher-ranked signature [`when_settled`] expects.
pub(crate) fn settled<F>(f: F) -> F
where
    F: for<'a> FnOnce(&Ctx<'a>, Result<Value<'a>, JsError>) + 'static,
{
    f
}

/// Call `done` with the value, or with the settled result once it is a promise.
pub(crate) fn when_settled<'js>(
    ctx: &Ctx<'js>,
    value: Value<'js>,
    done: impl for<'a> FnOnce(&Ctx<'a>, Result<Value<'a>, JsError>) + 'static,
) -> rquickjs::Result<()> {
    let Some(promise) = value.as_promise().cloned() else {
        done(ctx, Ok(value));
        return Ok(());
    };
    let slot: Rc<RefCell<Option<Settle>>> = Rc::new(RefCell::new(Some(Box::new(done))));
    let ok_slot = slot.clone();
    let on_ok = Function::new(ctx.clone(), move |ctx: Ctx<'js>, value: Opt<Value<'js>>| {
        if let Some(done) = ok_slot.borrow_mut().take() {
            done(&ctx, Ok(value.0.unwrap_or_else(|| Value::new_undefined(ctx.clone()))));
        }
    })?;
    let on_error = Function::new(ctx.clone(), move |ctx: Ctx<'js>, reason: Opt<Value<'js>>| {
        if let Some(done) = slot.borrow_mut().take() {
            let reason = reason.0.unwrap_or_else(|| Value::new_undefined(ctx.clone()));
            done(&ctx, Err(error_from_value(&ctx, reason)));
        }
    })?;
    promise_then(&promise, on_ok, on_error)
}

fn promise_then<'js>(promise: &Promise<'js>, on_ok: Function<'js>, on_error: Function<'js>) -> rquickjs::Result<()> {
    let then: Function = promise.get("then")?;
    then.call::<_, Value>((rquickjs::function::This(promise.clone()), on_ok, on_error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The JSON the host got before the fast paths: `JSON.stringify`'s text, parsed by `serde_json`.
    fn stringified<'js>(ctx: &Ctx<'js>, value: Value<'js>) -> Option<serde_json::Value> {
        let text = ctx.json_stringify(value).ok()??.to_string().ok()?;
        serde_json::from_str(&text).ok()
    }

    #[test]
    fn primitives_cross_as_json_text_would() {
        let runtime = rquickjs::Runtime::new().unwrap();
        let context = rquickjs::Context::full(&runtime).unwrap();
        context.with(|ctx| {
            let sources = [
                "null",
                "true",
                "false",
                "0",
                "-0",
                "1",
                "-1",
                "2147483647",
                "2147483648",
                "-2147483649",
                "1.5",
                "-1.5",
                "0.1 + 0.2",
                "1e20",
                "1e21",
                "-1e21",
                "2 ** 53 + 2",
                "2 ** 63",
                "-(2 ** 63)",
                "2 ** 64",
                "2 ** 64 - 2048",
                "-(2 ** 63) - 4096",
                "5e-324",
                "1.7976931348623157e308",
                "NaN",
                "Infinity",
                "-Infinity",
                "''",
                "'text'",
                "'ünïcödé 🙂'",
                "'line\\nbreak \"quoted\"'",
            ];
            // JavaScript prints integers beyond 2^53 rounded and padded; those take the slow path.
            let padded =
                ["1e20", "2 ** 53 + 2", "2 ** 63", "-(2 ** 63)", "2 ** 64", "2 ** 64 - 2048", "-(2 ** 63) - 4096"];
            for source in sources {
                let value: Value = ctx.eval(source).unwrap();
                let expected = stringified(&ctx, value.clone());
                match primitive_json(&value) {
                    Some(fast) => assert_eq!(Some(fast), expected, "{source}"),
                    None => assert!(padded.contains(&source), "{source} took the slow path"),
                }
                // And back: the number or string JSON.parse would make of it.
                if let Some(json) = &expected {
                    let back = from_json(&ctx, json).unwrap();
                    let parsed: Value = ctx.json_parse(json.to_string()).unwrap();
                    assert_eq!(stringified(&ctx, back), stringified(&ctx, parsed), "{source}");
                }
            }
            // Lone surrogates, objects, and arrays take the slow path.
            for source in ["'\\ud800'", "({a: 1})", "[1, 2]"] {
                let value: Value = ctx.eval(source).unwrap();
                assert_eq!(primitive_json(&value), None, "{source}");
            }
            let int: Value = from_json(&ctx, &serde_json::json!(7)).unwrap();
            assert_eq!(int.as_int(), Some(7));
            let large: Value = from_json(&ctx, &serde_json::json!(3_000_000_000u64)).unwrap();
            assert_eq!(large.as_float(), Some(3e9));
        });
    }
}
