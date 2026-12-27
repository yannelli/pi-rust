//! Ported from `packages/mcp/test/lines.test.ts`.

use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;

use super::JsonRpcLineReader;
use crate::transport::{DEFAULT_MAX_MESSAGE_BYTES, TransportEvent, TransportSink};

fn start_reader(max_message_bytes: usize) -> (JsonRpcLineReader, UnboundedReceiver<TransportEvent>) {
    let (sink, events) = TransportSink::channel();
    (JsonRpcLineReader::new(sink, max_message_bytes), events)
}

fn feed(reader: &mut JsonRpcLineReader, bytes: &[u8], chunk_size: usize) {
    for chunk in bytes.chunks(chunk_size) {
        reader.read(chunk);
    }
}

/// The messages and errors reported so far.
fn reported(events: &mut UnboundedReceiver<TransportEvent>) -> (Vec<Value>, Vec<String>) {
    let (mut messages, mut errors) = (Vec::new(), Vec::new());
    while let Ok(event) = events.try_recv() {
        match event {
            TransportEvent::Message(message) => messages.push(message.to_value()),
            TransportEvent::Error(error) => errors.push(error.to_string()),
            TransportEvent::Closed => panic!("the reader never closes the sink"),
        }
    }
    (messages, errors)
}

#[test]
fn reads_a_message_split_across_many_chunks() {
    let (mut reader, mut events) = start_reader(DEFAULT_MAX_MESSAGE_BYTES);
    let message = json!({ "jsonrpc": "2.0", "id": 1, "result": { "text": "x".repeat(1024 * 1024) } });
    let bytes = format!("{message}\n").into_bytes();
    let (last, start) = bytes.split_last().unwrap();
    feed(&mut reader, start, 64);
    assert_eq!(reader.pending, start);
    reader.read(&[*last]);
    assert!(reader.pending.is_empty());
    assert_eq!(reported(&mut events), (vec![message], Vec::new()));
}

#[test]
fn handles_multi_byte_characters_crlf_blank_lines_and_several_messages_at_any_split() {
    let hello = json!({ "jsonrpc": "2.0", "id": 1, "result": { "text": "héllo 🌍" } });
    let notification = json!({ "jsonrpc": "2.0", "method": "notifications/x" });
    let empty = json!({ "jsonrpc": "2.0", "id": 2, "result": {} });
    let input = format!("{hello}\n\n{notification}\r\nnot json\n{empty}\n");
    let expected = vec![hello, notification, empty];
    for chunk_size in 1..=input.len() {
        let (mut reader, mut events) = start_reader(DEFAULT_MAX_MESSAGE_BYTES);
        feed(&mut reader, input.as_bytes(), chunk_size);
        reader.end();
        let (messages, errors) = reported(&mut events);
        assert_eq!(messages, expected, "{chunk_size}");
        assert_eq!(errors.len(), 1, "{chunk_size}: {errors:?}");
    }
}

#[test]
fn drops_an_oversized_message_and_keeps_reading_the_next_one() {
    let (mut reader, mut events) = start_reader(64);
    let next = json!({ "jsonrpc": "2.0", "id": 2, "result": {} });
    feed(&mut reader, "a".repeat(50).as_bytes(), 10);
    feed(&mut reader, format!("{}\n{next}\n", "a".repeat(50)).as_bytes(), 10);
    let (messages, errors) = reported(&mut events);
    assert_eq!(errors[0], "MCP stdio message exceeds 64 bytes");
    assert_eq!(messages, vec![next]);
}

#[test]
fn reports_a_message_without_its_newline_at_the_end() {
    let (mut reader, mut events) = start_reader(DEFAULT_MAX_MESSAGE_BYTES);
    feed(&mut reader, br#"{"jsonrpc":"2.0","#, 4);
    reader.end();
    let expected = vec!["MCP stdio server closed with an incomplete JSON-RPC message".to_string()];
    assert_eq!(reported(&mut events), (Vec::new(), expected));
}
