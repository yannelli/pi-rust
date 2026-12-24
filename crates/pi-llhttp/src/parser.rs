//! A safe wrapper over one llhttp parser. Callbacks run on the caller's thread, inside `execute`
//! and `finish`, with the parser available for queries such as the method or the status code.
#![allow(unsafe_code)]

use std::cell::{Cell, UnsafeCell};
use std::ffi::{CStr, c_char, c_int};
use std::ptr;

use crate::ffi::{self, llhttp_settings_t, llhttp_t};

/// Parse requests (`HTTP_REQUEST`) or responses (`HTTP_RESPONSE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Request = 1,
    Response = 2,
}

/// The events of one `execute` or `finish` call. Return 0 to go on; any other value stops the
/// parser and becomes its error (see llhttp's settings for the values each callback may use).
pub trait Callbacks {
    fn message_begin(&mut self, parser: &Parser) -> i32;
    fn url(&mut self, parser: &Parser, at: &[u8]) -> i32;
    fn status(&mut self, parser: &Parser, at: &[u8]) -> i32;
    fn header_field(&mut self, parser: &Parser, at: &[u8]) -> i32;
    fn header_value(&mut self, parser: &Parser, at: &[u8]) -> i32;
    /// Both the name and the value of a chunk extension.
    fn chunk_extension(&mut self, parser: &Parser, at: &[u8]) -> i32;
    /// 0, 1 to skip the body, or 2 to skip the body and stop as an upgrade.
    fn headers_complete(&mut self, parser: &Parser) -> i32;
    fn body(&mut self, parser: &Parser, at: &[u8]) -> i32;
    fn message_complete(&mut self, parser: &Parser) -> i32;
    fn chunk_header(&mut self, parser: &Parser) -> i32;
    fn chunk_complete(&mut self, parser: &Parser) -> i32;
}

/// The result of `execute`: llhttp's error number (0 on success) and, for an error, where it
/// stopped as an offset into the input when the position lies inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Executed {
    pub errno: i32,
    pub error_offset: Option<usize>,
}

/// A parser is running a callback and cannot start or restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Busy;

/// One llhttp parser. Not `Send`: callbacks borrow state from the calling thread.
pub struct Parser {
    raw: Box<UnsafeCell<llhttp_t>>,
    running: Cell<bool>,
}

struct Frame<'a> {
    parser: &'a Parser,
    callbacks: &'a mut dyn Callbacks,
}

impl Parser {
    pub fn new(kind: Kind) -> Self {
        // SAFETY: llhttp_t is plain data (integers and raw pointers), so all zeroes is valid;
        // llhttp_init sets every field before use.
        let raw = Box::new(UnsafeCell::new(unsafe { std::mem::zeroed::<llhttp_t>() }));
        // SAFETY: the parser is new, so no llhttp call runs on it; SETTINGS is static.
        unsafe { ffi::llhttp_init(raw.get(), kind as c_int, &SETTINGS) };
        Self { raw, running: Cell::new(false) }
    }

    fn raw(&self) -> *mut llhttp_t {
        self.raw.get()
    }

    /// Reset to the start state for `kind`, clearing the lenient flags.
    pub fn init(&self, kind: Kind) -> Result<(), Busy> {
        if self.running.get() {
            return Err(Busy);
        }
        // SAFETY: the pointer is to this parser's own llhttp_t, and no llhttp call is running
        // on it; SETTINGS is static, so it outlives the parser.
        unsafe { ffi::llhttp_init(self.raw(), kind as c_int, &SETTINGS) };
        Ok(())
    }

    /// Enable the lenient flags in `flags` (llhttp's `LENIENT_*` bits, which Node's
    /// `kLenient*` constants share).
    pub fn set_lenient(&self, flags: u32) {
        let setters: [(u32, unsafe extern "C" fn(*mut llhttp_t, c_int)); 10] = [
            (0x1, ffi::llhttp_set_lenient_headers),
            (0x2, ffi::llhttp_set_lenient_chunked_length),
            (0x4, ffi::llhttp_set_lenient_keep_alive),
            (0x8, ffi::llhttp_set_lenient_transfer_encoding),
            (0x10, ffi::llhttp_set_lenient_version),
            (0x20, ffi::llhttp_set_lenient_data_after_close),
            (0x40, ffi::llhttp_set_lenient_optional_lf_after_cr),
            (0x80, ffi::llhttp_set_lenient_optional_crlf_after_chunk),
            (0x100, ffi::llhttp_set_lenient_optional_cr_before_lf),
            (0x200, ffi::llhttp_set_lenient_spaces_after_chunk_size),
        ];
        for (bit, set) in setters {
            if flags & bit != 0 {
                // SAFETY: the setters only change lenient_flags of this parser's llhttp_t.
                unsafe { set(self.raw(), 1) };
            }
        }
    }

    /// Parse `data`, calling `callbacks` for each event.
    pub fn execute(&self, callbacks: &mut dyn Callbacks, data: &[u8]) -> Result<Executed, Busy> {
        let errno = self.run(callbacks, |raw| {
            // SAFETY: `data` stays borrowed for the call, and llhttp reads only inside it.
            unsafe { ffi::llhttp_execute(raw, data.as_ptr().cast::<c_char>(), data.len()) }
        })?;
        let error_offset = if errno == 0 {
            None
        } else {
            // SAFETY: reading a field of this parser's llhttp_t; no llhttp call is running.
            let position = unsafe { (*self.raw()).error_pos } as usize;
            let start = data.as_ptr() as usize;
            (position >= start && position <= start + data.len()).then(|| position - start)
        };
        Ok(Executed { errno, error_offset })
    }

    /// Tell the parser the input ended; it may complete a message read until the end.
    pub fn finish(&self, callbacks: &mut dyn Callbacks) -> Result<i32, Busy> {
        // SAFETY: llhttp_finish works on this parser's own llhttp_t.
        self.run(callbacks, |raw| unsafe { ffi::llhttp_finish(raw) })
    }

    fn run(&self, callbacks: &mut dyn Callbacks, call: impl FnOnce(*mut llhttp_t) -> c_int) -> Result<i32, Busy> {
        if self.running.replace(true) {
            return Err(Busy);
        }
        let mut frame = Frame { parser: self, callbacks };
        let raw = self.raw();
        // SAFETY: `frame` lives on this stack frame until `data` is cleared below, and the
        // callbacks only read it during `call`. `running` keeps a nested call from replacing it.
        unsafe { (*raw).data = ptr::from_mut(&mut frame).cast() };
        let errno = call(raw);
        // SAFETY: as above; the C call has returned.
        unsafe { (*raw).data = ptr::null_mut() };
        self.running.set(false);
        Ok(errno)
    }

    pub fn pause(&self) {
        // SAFETY: llhttp_pause only sets the error and reason fields, also from a callback.
        unsafe { ffi::llhttp_pause(self.raw()) }
    }

    pub fn resume(&self) {
        // SAFETY: llhttp_resume only clears a pause error.
        unsafe { ffi::llhttp_resume(self.raw()) }
    }

    pub fn resume_after_upgrade(&self) {
        // SAFETY: llhttp_resume_after_upgrade only clears an upgrade pause error.
        unsafe { ffi::llhttp_resume_after_upgrade(self.raw()) }
    }

    /// Set the reason llhttp reports with the next error a callback returns.
    pub fn set_error_reason(&self, reason: &'static CStr) {
        // SAFETY: the reason is static, so the pointer llhttp keeps stays valid.
        unsafe { ffi::llhttp_set_error_reason(self.raw(), reason.as_ptr()) }
    }

    /// The reason of the last error, or an empty string.
    pub fn error_reason(&self) -> &'static str {
        // SAFETY: llhttp's reasons are static C strings, from llhttp itself or set_error_reason.
        let reason = unsafe { (*self.raw()).reason };
        if reason.is_null() {
            return "";
        }
        // SAFETY: see above; a non-null reason is a NUL-terminated static string.
        unsafe { CStr::from_ptr(reason) }.to_str().unwrap_or("")
    }

    fn field<T>(&self, read: impl FnOnce(&llhttp_t) -> T) -> T {
        // SAFETY: a shared read of this parser's llhttp_t between or inside llhttp calls,
        // which do not hold references into it.
        read(unsafe { &*self.raw() })
    }

    pub fn kind(&self) -> Kind {
        if self.field(|raw| raw.kind) == Kind::Response as u8 { Kind::Response } else { Kind::Request }
    }

    pub fn method(&self) -> u8 {
        self.field(|raw| raw.method)
    }

    pub fn status_code(&self) -> u16 {
        self.field(|raw| raw.status_code)
    }

    pub fn http_major(&self) -> u8 {
        self.field(|raw| raw.http_major)
    }

    pub fn http_minor(&self) -> u8 {
        self.field(|raw| raw.http_minor)
    }

    pub fn upgrade(&self) -> bool {
        self.field(|raw| raw.upgrade != 0)
    }

    pub fn content_length(&self) -> u64 {
        self.field(|raw| raw.content_length)
    }

    pub fn should_keep_alive(&self) -> bool {
        // SAFETY: llhttp_should_keep_alive only reads the parser.
        unsafe { ffi::llhttp_should_keep_alive(self.raw()) != 0 }
    }

    pub fn message_needs_eof(&self) -> bool {
        // SAFETY: llhttp_message_needs_eof only reads the parser.
        unsafe { ffi::llhttp_message_needs_eof(self.raw()) != 0 }
    }

    #[cfg(test)]
    pub(crate) fn raw_for_test(&self) -> *mut llhttp_t {
        self.raw()
    }
}

/// The name of an HTTP method by llhttp's number (`allMethods` in Node), such as "M-SEARCH".
pub fn method_name(method: u8) -> Option<&'static str> {
    if method > 46 {
        return None;
    }
    // SAFETY: llhttp_method_name returns a static string for every method from 0 to 46.
    unsafe { CStr::from_ptr(ffi::llhttp_method_name(c_int::from(method))) }.to_str().ok()
}

/// The `HPE_*` name of an llhttp error number.
pub fn errno_name(errno: i32) -> Option<&'static str> {
    const NAMES: [(i32, &str); 37] = [
        (0, "HPE_OK"),
        (1, "HPE_INTERNAL"),
        (2, "HPE_STRICT"),
        (25, "HPE_CR_EXPECTED"),
        (3, "HPE_LF_EXPECTED"),
        (4, "HPE_UNEXPECTED_CONTENT_LENGTH"),
        (30, "HPE_UNEXPECTED_SPACE"),
        (5, "HPE_CLOSED_CONNECTION"),
        (6, "HPE_INVALID_METHOD"),
        (7, "HPE_INVALID_URL"),
        (8, "HPE_INVALID_CONSTANT"),
        (9, "HPE_INVALID_VERSION"),
        (10, "HPE_INVALID_HEADER_TOKEN"),
        (11, "HPE_INVALID_CONTENT_LENGTH"),
        (12, "HPE_INVALID_CHUNK_SIZE"),
        (13, "HPE_INVALID_STATUS"),
        (14, "HPE_INVALID_EOF_STATE"),
        (15, "HPE_INVALID_TRANSFER_ENCODING"),
        (16, "HPE_CB_MESSAGE_BEGIN"),
        (17, "HPE_CB_HEADERS_COMPLETE"),
        (18, "HPE_CB_MESSAGE_COMPLETE"),
        (19, "HPE_CB_CHUNK_HEADER"),
        (20, "HPE_CB_CHUNK_COMPLETE"),
        (21, "HPE_PAUSED"),
        (22, "HPE_PAUSED_UPGRADE"),
        (23, "HPE_PAUSED_H2_UPGRADE"),
        (24, "HPE_USER"),
        (26, "HPE_CB_URL_COMPLETE"),
        (27, "HPE_CB_STATUS_COMPLETE"),
        (32, "HPE_CB_METHOD_COMPLETE"),
        (33, "HPE_CB_VERSION_COMPLETE"),
        (28, "HPE_CB_HEADER_FIELD_COMPLETE"),
        (29, "HPE_CB_HEADER_VALUE_COMPLETE"),
        (34, "HPE_CB_CHUNK_EXTENSION_NAME_COMPLETE"),
        (35, "HPE_CB_CHUNK_EXTENSION_VALUE_COMPLETE"),
        (31, "HPE_CB_RESET"),
        (38, "HPE_CB_PROTOCOL_COMPLETE"),
    ];
    NAMES.iter().find(|(number, _)| *number == errno).map(|(_, name)| *name)
}

/// # Safety
/// `raw` must be a parser inside `Parser::run`, whose `data` points to the live `Frame`.
unsafe fn frame<'a>(raw: *mut llhttp_t) -> &'a mut Frame<'a> {
    // SAFETY: guaranteed by the caller.
    unsafe { &mut *(*raw).data.cast::<Frame<'a>>() }
}

/// # Safety
/// `at` and `length` must describe bytes llhttp passed to a data callback.
unsafe fn span<'a>(at: *const c_char, length: usize) -> &'a [u8] {
    if length == 0 {
        return &[];
    }
    // SAFETY: llhttp passes a pointer into the buffer being executed and a length inside it.
    unsafe { std::slice::from_raw_parts(at.cast::<u8>(), length) }
}

macro_rules! callback {
    ($name:ident, $method:ident) => {
        unsafe extern "C" fn $name(raw: *mut llhttp_t) -> c_int {
            // SAFETY: llhttp calls this only from llhttp_execute or llhttp_finish in Parser::run.
            let frame = unsafe { frame(raw) };
            frame.callbacks.$method(frame.parser)
        }
    };
}

macro_rules! data_callback {
    ($name:ident, $method:ident) => {
        unsafe extern "C" fn $name(raw: *mut llhttp_t, at: *const c_char, length: usize) -> c_int {
            // SAFETY: as in `callback!`; llhttp passes a span of the input.
            let (frame, data) = unsafe { (frame(raw), span(at, length)) };
            frame.callbacks.$method(frame.parser, data)
        }
    };
}

callback!(on_message_begin, message_begin);
data_callback!(on_url, url);
data_callback!(on_status, status);
data_callback!(on_header_field, header_field);
data_callback!(on_header_value, header_value);
data_callback!(on_chunk_extension, chunk_extension);
callback!(on_headers_complete, headers_complete);
data_callback!(on_body, body);
callback!(on_message_complete, message_complete);
callback!(on_chunk_header, chunk_header);
callback!(on_chunk_complete, chunk_complete);

/// The callbacks Node's parser registers (`node_http_parser.cc`).
static SETTINGS: llhttp_settings_t = llhttp_settings_t {
    on_message_begin: Some(on_message_begin),
    on_protocol: None,
    on_url: Some(on_url),
    on_status: Some(on_status),
    on_method: None,
    on_version: None,
    on_header_field: Some(on_header_field),
    on_header_value: Some(on_header_value),
    on_chunk_extension_name: Some(on_chunk_extension),
    on_chunk_extension_value: Some(on_chunk_extension),
    on_headers_complete: Some(on_headers_complete),
    on_body: Some(on_body),
    on_message_complete: Some(on_message_complete),
    on_protocol_complete: None,
    on_url_complete: None,
    on_status_complete: None,
    on_method_complete: None,
    on_version_complete: None,
    on_header_field_complete: None,
    on_header_value_complete: None,
    on_chunk_extension_name_complete: None,
    on_chunk_extension_value_complete: None,
    on_chunk_header: Some(on_chunk_header),
    on_chunk_complete: Some(on_chunk_complete),
    on_reset: None,
};
