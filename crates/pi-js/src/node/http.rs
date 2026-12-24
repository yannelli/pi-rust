//! Natives for `node:http`: `internalBinding('http_parser')` on llhttp, the parser Node uses.
//! `src/js/http_parser.js` wraps them in the `HTTPParser` and `ConnectionsList` classes.

use std::rc::Rc;

use rquickjs::{Constructor, Ctx, Object, TypedArray, Value};

use super::http_connections::{Connections, hrtime};
use super::http_parser::{Executor, HttpParser};
use super::set_fn;
use crate::error::JsError;
use crate::runtime::convert::{bytes_of, bytes_to_js, throw};
use crate::runtime::state::state;

/// llhttp's `HTTP_METHOD_MAP`: every method of `allMethods` but PRI and the RTSP ones.
const HTTP_METHODS: std::ops::RangeInclusive<u8> = 0..=33;
const QUERY: u8 = 46;

fn resource<T: Clone + 'static>(id: u64) -> Option<T> {
    state().resources.borrow().get(&id).and_then(|resource| resource.downcast_ref::<T>()).cloned()
}

fn parser(id: u64) -> Option<Rc<HttpParser>> {
    resource::<Rc<HttpParser>>(id)
}

fn busy(ctx: &Ctx<'_>) -> rquickjs::Error {
    throw(ctx, &JsError::new("HTTPParser is already running a callback").with_code("ERR_INVALID_STATE"))
}

/// The error object of Node's `Parser::Execute` for llhttp error `errno`.
fn parse_error<'js>(
    ctx: &Ctx<'js>,
    parser: &HttpParser,
    errno: i32,
    bytes_parsed: usize,
) -> rquickjs::Result<Value<'js>> {
    let reason = parser.llhttp.error_reason();
    let (code, reason) = match reason.split_once(':') {
        Some((code, reason)) if errno == pi_llhttp::errno::USER => (code, reason),
        _ => (pi_llhttp::errno_name(errno).unwrap_or("HPE_INTERNAL"), reason),
    };
    let constructor: Constructor = ctx.globals().get("Error")?;
    let error: Object = constructor.construct(("Parse Error",))?;
    error.set("bytesParsed", bytes_parsed as i32)?;
    error.set("code", code)?;
    error.set("reason", reason)?;
    Ok(error.into_value())
}

/// Run `execute` (with input) or `finish` (without), as Node's `Parser::Execute`.
fn run<'js>(
    ctx: Ctx<'js>,
    id: u64,
    this: Object<'js>,
    input: Option<TypedArray<'js, u8>>,
    buffer_prototype: Object<'js>,
) -> rquickjs::Result<Value<'js>> {
    let undefined = Value::new_undefined(ctx.clone());
    let Some(parser) = parser(id) else { return Ok(undefined) };
    let data = input.as_ref().map(|array| Rc::new(bytes_of(array)));
    *parser.current.borrow_mut() = data.clone();
    let mut executor =
        Executor { ctx: &ctx, this: &this, parser: &parser, buffer_prototype: &buffer_prototype, exception: None };
    let outcome = match &data {
        Some(bytes) => parser.llhttp.execute(&mut executor, bytes).map(|done| (done.errno, done.error_offset)),
        None => parser.llhttp.finish(&mut executor).map(|errno| (errno, None)),
    };
    *parser.current.borrow_mut() = None;
    let exception = executor.exception.take();
    let Ok((mut errno, offset)) = outcome else { return Err(busy(&ctx)) };
    let mut read = data.as_ref().map_or(0, |bytes| bytes.len());
    if errno != pi_llhttp::errno::OK {
        read = offset.unwrap_or(0);
        if errno == pi_llhttp::errno::PAUSED_UPGRADE {
            errno = pi_llhttp::errno::OK;
            parser.llhttp.resume_after_upgrade();
        }
    }
    if let Some(exception) = exception {
        return Err(ctx.throw(exception));
    }
    if !parser.llhttp.upgrade() && errno != pi_llhttp::errno::OK {
        return parse_error(&ctx, &parser, errno, read);
    }
    if data.is_none() {
        return Ok(undefined);
    }
    Ok(Value::new_number(ctx, read as f64))
}

fn initialize<'js>(
    ctx: Ctx<'js>,
    id: u64,
    this: Object<'js>,
    kind: i32,
    options: (f64, u32, Option<u64>),
) -> rquickjs::Result<()> {
    let (max_header_size, lenient, list) = options;
    let Some(parser) = parser(id) else { return Ok(()) };
    let kind = match kind {
        1 => pi_llhttp::Kind::Request,
        2 => pi_llhttp::Kind::Response,
        _ => return Err(throw(&ctx, &JsError::new("Invalid parser type").with_code("ERR_INVALID_ARG_VALUE"))),
    };
    parser.llhttp.init(kind).map_err(|_| busy(&ctx))?;
    parser.llhttp.set_lenient(lenient);
    parser.reset(max_header_size as u64);
    let list = list.and_then(resource::<Rc<Connections>>);
    *parser.connections.borrow_mut() = list.clone();
    if let Some(list) = list {
        // As in Node: a connection that sends nothing still counts against the headers timeout.
        parser.last_message_start.set(hrtime());
        list.add(&ctx, &this, &parser, true);
    }
    Ok(())
}

fn methods(all: bool) -> Vec<&'static str> {
    (0..=QUERY)
        .filter(|method| all || HTTP_METHODS.contains(method) || *method == QUERY)
        .filter_map(pi_llhttp::method_name)
        .collect()
}

fn list_call<'js>(
    ctx: Ctx<'js>,
    id: u64,
    pick: impl FnOnce(&Connections, &Ctx<'js>) -> Vec<Object<'js>>,
) -> Vec<Object<'js>> {
    resource::<Rc<Connections>>(id).map(|list| pick(&list, &ctx)).unwrap_or_default()
}

pub(crate) fn natives<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    object.set("version", pi_llhttp::VERSION)?;
    object.set("methods", methods(false))?;
    object.set("allMethods", methods(true))?;
    set_fn(&object, "create", || {
        let state = state();
        let id = state.next_id();
        state.resources.borrow_mut().insert(id, Box::new(Rc::new(HttpParser::new(id))));
        id
    })?;
    set_fn(
        &object,
        "initialize",
        |ctx: Ctx<'js>, id: u64, this: Object<'js>, kind: i32, max: f64, lenient: u32, list: Option<u64>| {
            initialize(ctx, id, this, kind, (max, lenient, list))
        },
    )?;
    set_fn(
        &object,
        "execute",
        |ctx: Ctx<'js>, id: u64, this: Object<'js>, input: TypedArray<'js, u8>, prototype: Object<'js>| {
            run(ctx, id, this, Some(input), prototype)
        },
    )?;
    set_fn(&object, "finish", |ctx: Ctx<'js>, id: u64, this: Object<'js>, prototype: Object<'js>| {
        run(ctx, id, this, None, prototype)
    })?;
    set_fn(&object, "pause", |id: u64| {
        if let Some(parser) = parser(id) {
            parser.llhttp.pause();
        }
    })?;
    set_fn(&object, "resume", |id: u64| {
        if let Some(parser) = parser(id) {
            parser.llhttp.resume();
        }
    })?;
    set_fn(&object, "currentBuffer", |ctx: Ctx<'js>, id: u64| {
        let current = parser(id).and_then(|parser| parser.current.borrow().clone());
        bytes_to_js(&ctx, current.map(|bytes| bytes.to_vec()).unwrap_or_default())
    })?;
    set_fn(&object, "remove", |id: u64| {
        if let Some(parser) = parser(id)
            && let Some(list) = parser.connections.borrow().as_ref()
        {
            list.remove(&parser);
        }
    })?;
    set_fn(&object, "close", |id: u64| {
        let removed = state().resources.borrow_mut().remove(&id);
        drop(removed);
    })?;
    set_fn(&object, "listCreate", || state().insert_resource(Box::new(Rc::new(Connections::default()))))?;
    set_fn(&object, "listAll", |ctx: Ctx<'js>, id: u64| list_call(ctx, id, Connections::all))?;
    set_fn(&object, "listIdle", |ctx: Ctx<'js>, id: u64| list_call(ctx, id, Connections::idle))?;
    set_fn(&object, "listActive", |ctx: Ctx<'js>, id: u64| list_call(ctx, id, Connections::active))?;
    set_fn(&object, "listExpired", |ctx: Ctx<'js>, id: u64, headers: f64, request: f64| {
        list_call(ctx, id, |list, ctx| list.expired(ctx, headers as u32, request as u32))
    })?;
    Ok(object)
}
