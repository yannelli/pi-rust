//! One `HTTPParser` of `internalBinding('http_parser')`: llhttp with the callbacks of Node's
//! `node_http_parser.cc`, which call the parser object's `kOn*` functions.

use std::cell::{Cell, RefCell};
use std::ffi::CStr;
use std::rc::Rc;

use pi_llhttp::{Callbacks, Parser};
use rquickjs::function::Args;
use rquickjs::{Coerced, Ctx, Function, Object, TypedArray, Value};

use super::http_connections::{Connections, hrtime};
use super::http_fields::{Fields, MAX_FIELDS};

const ON_MESSAGE_BEGIN: u32 = 0;
const ON_HEADERS: u32 = 1;
const ON_HEADERS_COMPLETE: u32 = 2;
const ON_BODY: u32 = 3;
const ON_MESSAGE_COMPLETE: u32 = 4;
/// Node's limit on the chunk extensions of one chunk.
const MAX_CHUNK_EXTENSIONS: u64 = 16384;
const HEADER_OVERFLOW: &CStr = c"HPE_HEADER_OVERFLOW:Header overflow";
const EXTENSIONS_OVERFLOW: &CStr = c"HPE_CHUNK_EXTENSIONS_OVERFLOW:Chunk extensions overflow";
const JS_EXCEPTION: &CStr = c"HPE_JS_EXCEPTION:JS Exception";

pub(super) struct HttpParser {
    pub(super) llhttp: Parser,
    pub(super) id: u64,
    fields: RefCell<Fields>,
    header_nread: Cell<u64>,
    chunk_extensions_nread: Cell<u64>,
    max_header_size: Cell<u64>,
    have_flushed: Cell<bool>,
    pub(super) headers_completed: Cell<bool>,
    /// When the current message began (`uv_hrtime`), or 0 between messages.
    pub(super) last_message_start: Cell<u64>,
    pub(super) connections: RefCell<Option<Rc<Connections>>>,
    /// The input of the running `execute`, for `getCurrentBuffer`.
    pub(super) current: RefCell<Option<Rc<Vec<u8>>>>,
}

impl HttpParser {
    pub(super) fn new(id: u64) -> Self {
        Self {
            llhttp: Parser::new(pi_llhttp::Kind::Request),
            id,
            fields: RefCell::default(),
            header_nread: Cell::new(0),
            chunk_extensions_nread: Cell::new(0),
            max_header_size: Cell::new(0),
            have_flushed: Cell::new(false),
            headers_completed: Cell::new(false),
            last_message_start: Cell::new(0),
            connections: RefCell::new(None),
            current: RefCell::new(None),
        }
    }

    /// Node's `Parser::Init` after `llhttp_init`.
    pub(super) fn reset(&self, max_header_size: u64) {
        self.header_nread.set(0);
        self.fields.borrow_mut().reset();
        self.have_flushed.set(false);
        self.headers_completed.set(false);
        self.max_header_size.set(max_header_size);
    }

    pub(super) fn key(&self) -> (u64, u64) {
        (self.last_message_start.get(), self.id)
    }

    fn connections(&self) -> Option<Rc<Connections>> {
        self.connections.borrow().clone()
    }

    fn track_header(&self, length: usize) -> i32 {
        let read = self.header_nread.get() + length as u64;
        self.header_nread.set(read);
        if read >= self.max_header_size.get() {
            self.llhttp.set_error_reason(HEADER_OVERFLOW);
            return pi_llhttp::errno::USER;
        }
        0
    }
}

/// The JavaScript side of one `execute` or `finish` call.
pub(super) struct Executor<'a, 'js> {
    pub(super) ctx: &'a Ctx<'js>,
    pub(super) this: &'a Object<'js>,
    pub(super) parser: &'a Rc<HttpParser>,
    pub(super) buffer_prototype: &'a Object<'js>,
    /// The first exception a callback threw; `execute` rethrows it (Node's `got_exception_`).
    pub(super) exception: Option<Value<'js>>,
}

impl<'js> Executor<'_, 'js> {
    fn callback(&self, index: u32) -> Option<Function<'js>> {
        self.this.get::<_, Value>(index).ok().and_then(|value| value.into_function())
    }

    fn fail(&mut self, error: rquickjs::Error) {
        let value = match error {
            rquickjs::Error::Exception => self.ctx.catch(),
            other => rquickjs::Exception::from_message(self.ctx.clone(), &other.to_string())
                .map(|exception| exception.into_value())
                .unwrap_or_else(|_| Value::new_undefined(self.ctx.clone())),
        };
        self.exception.get_or_insert(value);
    }

    fn call(
        &mut self,
        function: &Function<'js>,
        args: impl FnOnce(&mut Args<'js>) -> rquickjs::Result<()>,
    ) -> Option<Value<'js>> {
        let mut list = Args::new(self.ctx.clone(), 2);
        let result = list.this(self.this.clone()).and_then(|()| args(&mut list)).and_then(|()| function.call_arg(list));
        result.map_err(|error| self.fail(error)).ok()
    }

    /// Hand the collected header lines and URL to `kOnHeaders` (Node's `Flush`).
    fn flush(&mut self) -> bool {
        let Some(function) = self.callback(ON_HEADERS) else { return true };
        let fields = self.parser.fields.borrow();
        let ctx = self.ctx;
        let args =
            fields.headers(ctx).map(|headers| headers.into_value()).and_then(|headers| Ok((headers, fields.url(ctx)?)));
        drop(fields);
        let ok = match args {
            Ok((headers, url)) => self.call(&function, |list| list.push_args([headers, url])).is_some(),
            Err(error) => {
                self.fail(error);
                false
            }
        };
        self.parser.fields.borrow_mut().reset_url();
        self.parser.have_flushed.set(true);
        ok
    }

    fn headers_complete_args(&self, list: &mut Args<'js>) -> rquickjs::Result<()> {
        let parser = self.parser;
        let llhttp = &parser.llhttp;
        let undefined = Value::new_undefined(self.ctx.clone());
        let fields = parser.fields.borrow();
        let (headers, url) = if parser.have_flushed.get() {
            (undefined.clone(), undefined.clone())
        } else {
            let url = if self.is_request() { fields.url(self.ctx)? } else { undefined.clone() };
            (fields.headers(self.ctx)?.into_value(), url)
        };
        list.push_arg(llhttp.http_major())?;
        list.push_arg(llhttp.http_minor())?;
        list.push_arg(headers)?;
        list.push_arg(if self.is_request() {
            Value::new_int(self.ctx.clone(), i32::from(llhttp.method()))
        } else {
            undefined.clone()
        })?;
        list.push_arg(url)?;
        if self.is_request() {
            list.push_args([undefined.clone(), undefined])?;
        } else {
            list.push_arg(llhttp.status_code())?;
            list.push_arg(fields.status(self.ctx)?)?;
        }
        list.push_arg(llhttp.upgrade())?;
        list.push_arg(llhttp.should_keep_alive())
    }

    fn is_request(&self) -> bool {
        self.parser.llhttp.kind() == pi_llhttp::Kind::Request
    }
}

impl Callbacks for Executor<'_, '_> {
    fn message_begin(&mut self, _: &Parser) -> i32 {
        let parser = self.parser;
        let connections = parser.connections();
        if let Some(list) = &connections {
            list.remove(parser);
        }
        parser.fields.borrow_mut().begin();
        parser.headers_completed.set(false);
        parser.chunk_extensions_nread.set(0);
        parser.last_message_start.set(hrtime());
        if let Some(list) = &connections {
            list.add(self.ctx, self.this, parser, true);
        }
        match self.callback(ON_MESSAGE_BEGIN) {
            Some(function) if self.call(&function, |_| Ok(())).is_none() => -1,
            _ => 0,
        }
    }

    fn url(&mut self, _: &Parser, at: &[u8]) -> i32 {
        let error = self.parser.track_header(at.len());
        if error == 0 {
            self.parser.fields.borrow_mut().add_url(at);
        }
        error
    }

    fn status(&mut self, _: &Parser, at: &[u8]) -> i32 {
        let error = self.parser.track_header(at.len());
        if error == 0 {
            self.parser.fields.borrow_mut().add_status(at);
        }
        error
    }

    fn header_field(&mut self, _: &Parser, at: &[u8]) -> i32 {
        let error = self.parser.track_header(at.len());
        if error != 0 {
            return error;
        }
        let mut fields = self.parser.fields.borrow_mut();
        if fields.num_fields == fields.num_values {
            fields.num_fields += 1;
            if fields.num_fields == MAX_FIELDS {
                drop(fields);
                if !self.flush() {
                    return -1;
                }
                fields = self.parser.fields.borrow_mut();
                fields.num_fields = 1;
                fields.num_values = 0;
            }
            fields.reset_name();
        }
        fields.add_name(at);
        0
    }

    fn header_value(&mut self, _: &Parser, at: &[u8]) -> i32 {
        let error = self.parser.track_header(at.len());
        if error == 0 {
            self.parser.fields.borrow_mut().add_value(at);
        }
        error
    }

    fn chunk_extension(&mut self, parser: &Parser, at: &[u8]) -> i32 {
        let read = self.parser.chunk_extensions_nread.get() + at.len() as u64;
        self.parser.chunk_extensions_nread.set(read);
        if read > MAX_CHUNK_EXTENSIONS {
            parser.set_error_reason(EXTENSIONS_OVERFLOW);
            return pi_llhttp::errno::USER;
        }
        0
    }

    fn headers_complete(&mut self, _: &Parser) -> i32 {
        let parser = self.parser;
        parser.headers_completed.set(true);
        parser.header_nread.set(0);
        let Some(function) = self.callback(ON_HEADERS_COMPLETE) else { return 0 };
        if parser.have_flushed.get() && !self.flush() {
            return -1;
        }
        let mut list = Args::new(self.ctx.clone(), 9);
        let prepared = list.this(self.this.clone()).and_then(|()| self.headers_complete_args(&mut list));
        {
            let mut fields = parser.fields.borrow_mut();
            fields.num_fields = 0;
            fields.num_values = 0;
        }
        let result =
            prepared.and_then(|()| function.call_arg::<Value>(list)).and_then(|value| value.get::<Coerced<i64>>());
        match result {
            Ok(Coerced(value)) => value as i32,
            Err(error) => {
                self.fail(error);
                -1
            }
        }
    }

    fn body(&mut self, parser: &Parser, at: &[u8]) -> i32 {
        if at.is_empty() {
            return 0;
        }
        let Some(function) = self.callback(ON_BODY) else { return 0 };
        let chunk = TypedArray::<u8>::new_copy(self.ctx.clone(), at).and_then(|chunk| {
            let object = chunk.as_object().clone();
            object.set_prototype(Some(self.buffer_prototype))?;
            Ok(object)
        });
        let called = match chunk {
            Ok(chunk) => self.call(&function, |list| list.push_arg(chunk)).is_some(),
            Err(error) => {
                self.fail(error);
                false
            }
        };
        if called {
            return 0;
        }
        parser.set_error_reason(JS_EXCEPTION);
        pi_llhttp::errno::USER
    }

    fn message_complete(&mut self, _: &Parser) -> i32 {
        let parser = self.parser;
        let connections = parser.connections();
        if let Some(list) = &connections {
            list.remove(parser);
        }
        parser.last_message_start.set(0);
        if let Some(list) = &connections {
            list.add(self.ctx, self.this, parser, false);
        }
        if parser.fields.borrow().num_fields > 0 && !self.flush() {
            return -1;
        }
        match self.callback(ON_MESSAGE_COMPLETE) {
            Some(function) if self.call(&function, |_| Ok(())).is_none() => -1,
            _ => 0,
        }
    }

    fn chunk_header(&mut self, _: &Parser) -> i32 {
        self.parser.header_nread.set(0);
        self.parser.chunk_extensions_nread.set(0);
        0
    }

    fn chunk_complete(&mut self, _: &Parser) -> i32 {
        self.parser.header_nread.set(0);
        0
    }
}
