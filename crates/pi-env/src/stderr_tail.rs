//! The daemon's stderr before `hello` (upstream `withStderr` in `connection.ts`): decoded as a UTF-8 stream, kept as
//! a short tail, and added to the error that ends a start.

use std::sync::LazyLock;

use regex::Regex;

/// How much stderr a startup error shows: short, because a tool error can reach the model.
pub(crate) const STDERR_TAIL_CHARS: usize = 2000;
const STDERR_TAIL_LINES: usize = 20;

/// Node's `stripVTControlCharacters` pattern, with ASCII digits as in JavaScript's `\d`.
static VT_CONTROL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"[\x1b\x{9b}][\[\]()#;?]*",
        r"(?:(?:(?:(?:;[-a-zA-Z0-9/#&.:=?%@~_]+)*",
        r"|[a-zA-Z0-9]+(?:;[-a-zA-Z0-9/#&.:=?%@~_]*)*)?",
        r"(?:\x07|\x1b\x5c|\x{9c}))",
        r"|(?:(?:[0-9]{1,4}(?:;[0-9]{0,4})*)?",
        r"[0-9A-PR-TZcf-nq-uy=><~]))",
    ))
    .expect("valid VT control pattern")
});

/// Decodes UTF-8 that arrives in chunks, as Node's `setEncoding("utf8")`: a character split across two chunks is
/// decoded whole, and invalid bytes become U+FFFD.
#[derive(Default)]
pub(crate) struct Utf8Stream {
    pending: Vec<u8>,
}

impl Utf8Stream {
    /// The text of `chunk`, keeping the bytes of a character it ends in the middle of for the next chunk.
    pub fn push(&mut self, chunk: &[u8]) -> String {
        self.pending.extend_from_slice(chunk);
        let mut text = String::new();
        let mut rest = self.pending.as_slice();
        loop {
            match std::str::from_utf8(rest) {
                Ok(valid) => {
                    text.push_str(valid);
                    rest = &[];
                    break;
                }
                Err(error) => {
                    let (valid, after) = rest.split_at(error.valid_up_to());
                    text.push_str(std::str::from_utf8(valid).expect("checked prefix"));
                    let Some(invalid) = error.error_len() else {
                        rest = after;
                        break;
                    };
                    text.push(char::REPLACEMENT_CHARACTER);
                    rest = &after[invalid..];
                }
            }
        }
        self.pending = rest.to_vec();
        text
    }

    /// The end of the stream: an unfinished character becomes U+FFFD.
    pub fn finish(&mut self) -> String {
        let text = String::from_utf8_lossy(&self.pending).into_owned();
        self.pending.clear();
        text
    }
}

/// Append `text` to `tail`, keeping its last `STDERR_TAIL_CHARS` characters.
pub(crate) fn push_tail(tail: &mut String, text: &str) {
    tail.push_str(text);
    let excess = tail.chars().count().saturating_sub(STDERR_TAIL_CHARS);
    if excess > 0 {
        let cut = tail.char_indices().nth(excess).map_or(tail.len(), |(index, _)| index);
        tail.drain(..cut);
    }
}

/// `message` plus the last lines of `stderr`. The remote machine wrote that text, so terminal escapes and control
/// characters are removed.
pub(crate) fn with_stderr(message: &str, stderr: &str) -> String {
    let normalized = stderr.replace("\r\n", "\n").replace('\r', "\n");
    let text: String = VT_CONTROL
        .replace_all(&normalized, "")
        .chars()
        .filter(|&char| {
            let code = char as u32;
            char == '\n' || char == '\t' || (code >= 0x20 && !(0x7f..=0x9f).contains(&code))
        })
        .collect();
    let lines: Vec<&str> = text.split('\n').map(str::trim_end).filter(|line| !line.is_empty()).collect();
    if lines.is_empty() {
        return message.to_string();
    }
    let start = lines.len().saturating_sub(STDERR_TAIL_LINES);
    format!("{message}\nremote stderr:\n{}", lines[start..].join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_characters_split_across_chunks() {
        for character in ["\u{e9}", "\u{9519}", "\u{1f600}"] {
            let bytes = format!("prefix {character} suffix\n").into_bytes();
            let split = "prefix ".len() + 1;
            let mut stream = Utf8Stream::default();
            let first = stream.push(&bytes[..split]);
            let second = stream.push(&bytes[split..]);
            assert_eq!(first, "prefix ");
            assert_eq!(format!("{first}{second}{}", stream.finish()), format!("prefix {character} suffix\n"));
        }
    }

    #[test]
    fn replaces_invalid_bytes_and_an_unfinished_character() {
        let mut stream = Utf8Stream::default();
        assert_eq!(stream.push(b"a\xffb"), "a\u{fffd}b");
        assert_eq!(stream.push(&[0x78, 0xf0, 0x9f]), "x");
        assert_eq!(stream.finish(), "\u{fffd}");
    }

    #[test]
    fn keeps_the_last_characters_of_the_tail() {
        let mut tail = String::new();
        push_tail(&mut tail, &"a".repeat(STDERR_TAIL_CHARS));
        push_tail(&mut tail, "\u{e9}\u{e9}");
        assert_eq!(tail.chars().count(), STDERR_TAIL_CHARS);
        assert!(tail.ends_with("a\u{e9}\u{e9}"));
    }

    #[test]
    fn strips_escape_sequences_and_keeps_the_message_without_printable_stderr() {
        assert_eq!(with_stderr("failed", " \n\u{7}\u{1b}[0m\n"), "failed");
        assert_eq!(with_stderr("failed", "\u{1b}]0;title\u{7}ok\u{1b}[1;31m!\n"), "failed\nremote stderr:\nok!");
    }
}
