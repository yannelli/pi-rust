#![allow(unsafe_code)]

use super::*;

#[derive(Default)]
struct Log {
    events: Vec<String>,
    headers_result: i32,
}

impl Callbacks for Log {
    fn message_begin(&mut self, _: &Parser) -> i32 {
        self.events.push("begin".into());
        0
    }
    fn url(&mut self, _: &Parser, at: &[u8]) -> i32 {
        self.events.push(format!("url {}", String::from_utf8_lossy(at)));
        0
    }
    fn status(&mut self, _: &Parser, at: &[u8]) -> i32 {
        self.events.push(format!("status {}", String::from_utf8_lossy(at)));
        0
    }
    fn header_field(&mut self, _: &Parser, at: &[u8]) -> i32 {
        self.events.push(format!("field {}", String::from_utf8_lossy(at)));
        0
    }
    fn header_value(&mut self, _: &Parser, at: &[u8]) -> i32 {
        self.events.push(format!("value {}", String::from_utf8_lossy(at)));
        0
    }
    fn chunk_extension(&mut self, _: &Parser, at: &[u8]) -> i32 {
        self.events.push(format!("ext {}", String::from_utf8_lossy(at)));
        0
    }
    fn headers_complete(&mut self, parser: &Parser) -> i32 {
        self.events.push(format!(
            "headers {} {} {}.{} keep-alive={} upgrade={}",
            method_name(parser.method()).unwrap_or("?"),
            parser.status_code(),
            parser.http_major(),
            parser.http_minor(),
            parser.should_keep_alive(),
            parser.upgrade()
        ));
        self.headers_result
    }
    fn body(&mut self, _: &Parser, at: &[u8]) -> i32 {
        self.events.push(format!("body {}", String::from_utf8_lossy(at)));
        0
    }
    fn message_complete(&mut self, _: &Parser) -> i32 {
        self.events.push("complete".into());
        0
    }
    fn chunk_header(&mut self, parser: &Parser) -> i32 {
        self.events.push(format!("chunk {}", parser.content_length()));
        0
    }
    fn chunk_complete(&mut self, _: &Parser) -> i32 {
        self.events.push("chunk done".into());
        0
    }
}

#[test]
fn layout_matches_the_c_struct() {
    let parser = Parser::new(Kind::Response);
    let raw = parser.raw_for_test();
    // SAFETY: the getters read the parser through the C struct's offsets.
    unsafe {
        assert_eq!(ffi::llhttp_get_type(raw), 2);
        let mut log = Log::default();
        parser.execute(&mut log, b"HTTP/1.0 404 Nope\r\nContent-Length: 0\r\n\r\n").unwrap();
        assert_eq!(ffi::llhttp_get_status_code(raw), 404);
        assert_eq!(ffi::llhttp_get_http_minor(raw), 0);
        assert_eq!(parser.status_code(), 404);
        assert_eq!(parser.http_minor(), 0);
        let request = Parser::new(Kind::Request);
        request.execute(&mut log, b"PURGE / HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(ffi::llhttp_get_method(request.raw_for_test()), request.method());
    }
}

#[test]
fn parses_a_chunked_request_split_across_calls() {
    let parser = Parser::new(Kind::Request);
    let mut log = Log::default();
    let input = b"POST /a?b HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n3;e=1\r\nabc\r\n0\r\nT: 1\r\n\r\n";
    for part in input.chunks(7) {
        assert_eq!(parser.execute(&mut log, part).unwrap().errno, errno::OK);
    }
    let expected = "begin|url /a|url ?b|field H|field ost|value x|field Transf|field er-Enco|field ding|value c|\
                    value hunked|headers POST 0 1.1 keep-alive=true upgrade=false|ext e|ext 1|chunk 3|body abc|\
                    chunk done|chunk 0|field T|value 1|chunk done|complete";
    assert_eq!(log.events.join("|"), expected);
}

#[test]
fn reports_errors_with_their_position() {
    let parser = Parser::new(Kind::Request);
    let mut log = Log::default();
    let result = parser.execute(&mut log, b"GET / HTTP/1.1\r\nBad Header: x\r\n\r\n").unwrap();
    assert_eq!(errno_name(result.errno), Some("HPE_INVALID_HEADER_TOKEN"));
    assert_eq!(parser.error_reason(), "Invalid header token");
    assert_eq!(result.error_offset, Some(19));
    let after = parser.execute(&mut log, b"x").unwrap();
    assert_eq!(after.errno, result.errno);
}

#[test]
fn upgrade_pauses_and_lenient_flags_apply() {
    let parser = Parser::new(Kind::Request);
    let mut log = Log { headers_result: 2, ..Log::default() };
    let input = b"GET / HTTP/1.1\r\nConnection: upgrade\r\nUpgrade: x\r\n\r\nrest";
    let result = parser.execute(&mut log, input).unwrap();
    assert_eq!(result.errno, errno::PAUSED_UPGRADE);
    assert_eq!(result.error_offset, Some(input.len() - 4));
    parser.resume_after_upgrade();

    let strict = Parser::new(Kind::Request);
    let obs_fold = b"GET / HTTP/1.1\r\nA: b\r\n  c\r\n\r\n";
    assert_eq!(
        errno_name(strict.execute(&mut Log::default(), obs_fold).unwrap().errno),
        Some("HPE_INVALID_HEADER_TOKEN")
    );
    let lenient = Parser::new(Kind::Request);
    lenient.set_lenient(0x3ff);
    assert_eq!(lenient.execute(&mut Log::default(), obs_fold).unwrap().errno, errno::OK);
}

#[test]
fn finish_completes_a_body_read_until_close() {
    let parser = Parser::new(Kind::Response);
    let mut log = Log::default();
    assert_eq!(parser.execute(&mut log, b"HTTP/1.1 200 OK\r\n\r\nhello").unwrap().errno, 0);
    assert!(parser.message_needs_eof());
    assert_eq!(parser.finish(&mut log).unwrap(), 0);
    assert_eq!(log.events.last().map(String::as_str), Some("complete"));

    let cut = Parser::new(Kind::Request);
    cut.execute(&mut Log::default(), b"GET / HT").unwrap();
    assert_eq!(cut.finish(&mut Log::default()).unwrap(), errno::INVALID_EOF_STATE);
    assert_eq!(cut.error_reason(), "Invalid EOF state");
}

struct Nested<'a> {
    parser: &'a Parser,
    inner: Option<Result<Executed, Busy>>,
}

impl Callbacks for Nested<'_> {
    fn message_begin(&mut self, _: &Parser) -> i32 {
        self.inner = Some(self.parser.execute(&mut Log::default(), b"x"));
        self.parser.pause();
        0
    }
    fn url(&mut self, _: &Parser, _: &[u8]) -> i32 {
        0
    }
    fn status(&mut self, _: &Parser, _: &[u8]) -> i32 {
        0
    }
    fn header_field(&mut self, _: &Parser, _: &[u8]) -> i32 {
        0
    }
    fn header_value(&mut self, _: &Parser, _: &[u8]) -> i32 {
        0
    }
    fn chunk_extension(&mut self, _: &Parser, _: &[u8]) -> i32 {
        0
    }
    fn headers_complete(&mut self, _: &Parser) -> i32 {
        0
    }
    fn body(&mut self, _: &Parser, _: &[u8]) -> i32 {
        0
    }
    fn message_complete(&mut self, _: &Parser) -> i32 {
        0
    }
    fn chunk_header(&mut self, _: &Parser) -> i32 {
        0
    }
    fn chunk_complete(&mut self, _: &Parser) -> i32 {
        0
    }
}

#[test]
fn a_callback_cannot_restart_its_parser_but_can_pause_it() {
    let parser = Parser::new(Kind::Request);
    let mut nested = Nested { parser: &parser, inner: None };
    assert_eq!(parser.execute(&mut nested, b"GET / HTTP/1.1\r\n\r\n").unwrap().errno, 0);
    assert_eq!(nested.inner, Some(Err(Busy)));
    assert_eq!(parser.init(Kind::Request), Ok(()));
    let paused = Parser::new(Kind::Request);
    paused.pause();
    assert_eq!(paused.execute(&mut Log::default(), b"GET").unwrap().errno, errno::PAUSED);
    paused.resume();
    assert_eq!(paused.execute(&mut Log::default(), b"GET").unwrap().errno, 0);
    assert_eq!(method_name(24), Some("M-SEARCH"));
    assert_eq!(method_name(47), None);
}
