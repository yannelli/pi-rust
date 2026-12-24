//! The URL, status text, and header lines of the message being parsed, kept as spans of one
//! buffer until they become JavaScript strings, as Node's `StringPtr`s do.

use rquickjs::{Array, Ctx, Value};

/// At this many header fields Node flushes the collected lines to JavaScript.
pub(super) const MAX_FIELDS: usize = 32;

#[derive(Clone, Copy, Default)]
struct Span {
    start: usize,
    len: usize,
}

pub(super) struct Fields {
    bytes: Vec<u8>,
    url: Span,
    status: Span,
    names: [Span; MAX_FIELDS],
    values: [Span; MAX_FIELDS],
    pub(super) num_fields: usize,
    pub(super) num_values: usize,
}

impl Default for Fields {
    fn default() -> Self {
        Self {
            bytes: Vec::new(),
            url: Span::default(),
            status: Span::default(),
            names: [Span::default(); MAX_FIELDS],
            values: [Span::default(); MAX_FIELDS],
            num_fields: 0,
            num_values: 0,
        }
    }
}

impl Fields {
    fn update(bytes: &mut Vec<u8>, span: &mut Span, data: &[u8]) {
        if span.len == 0 {
            span.start = bytes.len();
        } else if span.start + span.len != bytes.len() {
            // Not the last span written: move it to the end so the new part follows it.
            let start = bytes.len();
            bytes.extend_from_within(span.start..span.start + span.len);
            span.start = start;
        }
        bytes.extend_from_slice(data);
        span.len += data.len();
    }

    /// A new message: every span is dead, so the buffer starts over.
    pub(super) fn begin(&mut self) {
        self.num_fields = 0;
        self.num_values = 0;
        self.url = Span::default();
        self.status = Span::default();
        self.bytes.clear();
    }

    pub(super) fn reset(&mut self) {
        self.begin();
        self.bytes.shrink_to(4096);
    }

    pub(super) fn reset_url(&mut self) {
        self.url = Span::default();
    }

    pub(super) fn add_url(&mut self, data: &[u8]) {
        Self::update(&mut self.bytes, &mut self.url, data);
    }

    pub(super) fn add_status(&mut self, data: &[u8]) {
        Self::update(&mut self.bytes, &mut self.status, data);
    }

    /// Start a new field name in slot `num_fields - 1`.
    pub(super) fn reset_name(&mut self) {
        self.names[self.num_fields - 1] = Span::default();
    }

    pub(super) fn add_name(&mut self, data: &[u8]) {
        Self::update(&mut self.bytes, &mut self.names[self.num_fields - 1], data);
    }

    pub(super) fn add_value(&mut self, data: &[u8]) {
        if self.num_values != self.num_fields {
            self.num_values += 1;
            self.values[self.num_values - 1] = Span::default();
        }
        Self::update(&mut self.bytes, &mut self.values[self.num_values - 1], data);
    }

    fn text<'js>(&self, ctx: &Ctx<'js>, span: Span) -> rquickjs::Result<Value<'js>> {
        latin1(ctx, &self.bytes[span.start..span.start + span.len])
    }

    pub(super) fn url<'js>(&self, ctx: &Ctx<'js>) -> rquickjs::Result<Value<'js>> {
        self.text(ctx, self.url)
    }

    pub(super) fn status<'js>(&self, ctx: &Ctx<'js>) -> rquickjs::Result<Value<'js>> {
        self.text(ctx, self.status)
    }

    /// `[name, value, ...]` for the complete lines; values lose trailing spaces and tabs.
    pub(super) fn headers<'js>(&self, ctx: &Ctx<'js>) -> rquickjs::Result<Array<'js>> {
        let array = Array::new(ctx.clone())?;
        for index in 0..self.num_values {
            array.set(index * 2, self.text(ctx, self.names[index])?)?;
            let mut value = self.values[index];
            while value.len > 0 && matches!(self.bytes[value.start + value.len - 1], b' ' | b'\t') {
                value.len -= 1;
            }
            array.set(index * 2 + 1, self.text(ctx, value)?)?;
        }
        Ok(array)
    }
}

/// A JavaScript string with one character per byte, as V8's one-byte strings.
pub(super) fn latin1<'js>(ctx: &Ctx<'js>, bytes: &[u8]) -> rquickjs::Result<Value<'js>> {
    if bytes.is_ascii()
        && let Ok(text) = std::str::from_utf8(bytes)
    {
        return rquickjs::String::from_str(ctx.clone(), text).map(|text| text.into_value());
    }
    let text: String = bytes.iter().map(|&byte| char::from(byte)).collect();
    rquickjs::String::from_str(ctx.clone(), &text).map(|text| text.into_value())
}
