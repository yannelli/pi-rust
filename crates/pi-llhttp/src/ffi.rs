//! Declarations from `vendor/llhttp/include/llhttp.h` (llhttp 9.3.0).
#![allow(unsafe_code, non_camel_case_types)]

use std::ffi::{c_char, c_int, c_void};

/// `llhttp__internal_t`, laid out as in the header.
#[repr(C)]
pub(crate) struct llhttp_t {
    pub _index: i32,
    pub _span_pos0: *mut c_void,
    pub _span_cb0: *mut c_void,
    pub error: i32,
    pub reason: *const c_char,
    pub error_pos: *const c_char,
    pub data: *mut c_void,
    pub _current: *mut c_void,
    pub content_length: u64,
    pub kind: u8,
    pub method: u8,
    pub http_major: u8,
    pub http_minor: u8,
    pub header_state: u8,
    pub lenient_flags: u16,
    pub upgrade: u8,
    pub finish: u8,
    pub flags: u16,
    pub status_code: u16,
    pub initial_message_completed: u8,
    pub settings: *mut c_void,
}

pub(crate) type DataCallback = Option<unsafe extern "C" fn(*mut llhttp_t, *const c_char, usize) -> c_int>;
pub(crate) type Callback = Option<unsafe extern "C" fn(*mut llhttp_t) -> c_int>;

/// `llhttp_settings_t`.
#[repr(C)]
pub(crate) struct llhttp_settings_t {
    pub on_message_begin: Callback,
    pub on_protocol: DataCallback,
    pub on_url: DataCallback,
    pub on_status: DataCallback,
    pub on_method: DataCallback,
    pub on_version: DataCallback,
    pub on_header_field: DataCallback,
    pub on_header_value: DataCallback,
    pub on_chunk_extension_name: DataCallback,
    pub on_chunk_extension_value: DataCallback,
    pub on_headers_complete: Callback,
    pub on_body: DataCallback,
    pub on_message_complete: Callback,
    pub on_protocol_complete: Callback,
    pub on_url_complete: Callback,
    pub on_status_complete: Callback,
    pub on_method_complete: Callback,
    pub on_version_complete: Callback,
    pub on_header_field_complete: Callback,
    pub on_header_value_complete: Callback,
    pub on_chunk_extension_name_complete: Callback,
    pub on_chunk_extension_value_complete: Callback,
    pub on_chunk_header: Callback,
    pub on_chunk_complete: Callback,
    pub on_reset: Callback,
}

unsafe extern "C" {
    pub(crate) fn llhttp_init(parser: *mut llhttp_t, kind: c_int, settings: *const llhttp_settings_t);
    pub(crate) fn llhttp_execute(parser: *mut llhttp_t, data: *const c_char, len: usize) -> c_int;
    pub(crate) fn llhttp_finish(parser: *mut llhttp_t) -> c_int;
    pub(crate) fn llhttp_should_keep_alive(parser: *const llhttp_t) -> c_int;
    pub(crate) fn llhttp_message_needs_eof(parser: *const llhttp_t) -> c_int;
    pub(crate) fn llhttp_pause(parser: *mut llhttp_t);
    pub(crate) fn llhttp_resume(parser: *mut llhttp_t);
    pub(crate) fn llhttp_resume_after_upgrade(parser: *mut llhttp_t);
    pub(crate) fn llhttp_set_error_reason(parser: *mut llhttp_t, reason: *const c_char);
    pub(crate) fn llhttp_method_name(method: c_int) -> *const c_char;
    #[cfg(test)]
    pub(crate) fn llhttp_get_type(parser: *mut llhttp_t) -> u8;
    #[cfg(test)]
    pub(crate) fn llhttp_get_method(parser: *mut llhttp_t) -> u8;
    #[cfg(test)]
    pub(crate) fn llhttp_get_status_code(parser: *mut llhttp_t) -> c_int;
    #[cfg(test)]
    pub(crate) fn llhttp_get_http_minor(parser: *mut llhttp_t) -> u8;
    pub(crate) fn llhttp_set_lenient_headers(parser: *mut llhttp_t, enabled: c_int);
    pub(crate) fn llhttp_set_lenient_chunked_length(parser: *mut llhttp_t, enabled: c_int);
    pub(crate) fn llhttp_set_lenient_keep_alive(parser: *mut llhttp_t, enabled: c_int);
    pub(crate) fn llhttp_set_lenient_transfer_encoding(parser: *mut llhttp_t, enabled: c_int);
    pub(crate) fn llhttp_set_lenient_version(parser: *mut llhttp_t, enabled: c_int);
    pub(crate) fn llhttp_set_lenient_data_after_close(parser: *mut llhttp_t, enabled: c_int);
    pub(crate) fn llhttp_set_lenient_optional_lf_after_cr(parser: *mut llhttp_t, enabled: c_int);
    pub(crate) fn llhttp_set_lenient_optional_crlf_after_chunk(parser: *mut llhttp_t, enabled: c_int);
    pub(crate) fn llhttp_set_lenient_optional_cr_before_lf(parser: *mut llhttp_t, enabled: c_int);
    pub(crate) fn llhttp_set_lenient_spaces_after_chunk_size(parser: *mut llhttp_t, enabled: c_int);
}
