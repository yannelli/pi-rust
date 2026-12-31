//! The daemon's stderr before `hello` (upstream `withStderr` in `connection.ts`): decoded as a UTF-8 stream, kept as
//! a short tail, and added to the error that ends a start.

/// How much stderr a startup error shows, in UTF-16 units as upstream's `slice`: short, because a tool error can
/// reach the model.
pub(crate) const STDERR_TAIL_CHARS: usize = 2000;
const STDERR_TAIL_LINES: usize = 20;

const ESC: char = '\u{1b}';
const CSI: char = '\u{9b}';

/// `text` without the escape sequences Node's `stripVTControlCharacters` removes. Its pattern, with `\d` as ASCII
/// digits:
///
/// ```text
/// [\x1b\x9b][\[\]()#;?]*(?:(?:(?:(?:;[-a-zA-Z\d/#&.:=?%@~_]+)*|[a-zA-Z\d]+(?:;[-a-zA-Z\d/#&.:=?%@~_]*)*)?
///     (?:\x07|\x1b\\|\x9c))|(?:(?:\d{1,4}(?:;\d{0,4})*)?[\dA-PR-TZcf-nq-uy=><~]))
/// ```
fn strip_vt_control(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut kept = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        match sequence_end(&chars, at) {
            Some(end) => at = end,
            None => {
                kept.push(chars[at]);
                at += 1;
            }
        }
    }
    kept
}

/// Where the sequence that starts at `start` ends, in the order a backtracking regex tries the pattern: the longest
/// `[\[\]()#;?]*` prefix first, a terminated string before a final character.
fn sequence_end(chars: &[char], start: usize) -> Option<usize> {
    if chars[start] != ESC && chars[start] != CSI {
        return None;
    }
    let prefix_end = (start + 1..chars.len()).find(|&at| !"[]()#;?".contains(chars[at])).unwrap_or(chars.len());
    (start + 1..=prefix_end).rev().find_map(|at| terminated_string_end(chars, at).or_else(|| final_char_end(chars, at)))
}

fn is_string_char(char: char) -> bool {
    char.is_ascii_alphanumeric() || "-/#&.:=?%@~_".contains(char)
}

/// `(?:(?:;S+)*|[a-zA-Z\d]+(?:;S*)*)?` then BEL, `ESC \` or ST. Every way to read the body stops before the first
/// character outside `S` and `;`, so the body is that whole run or nothing matches here.
fn terminated_string_end(chars: &[char], at: usize) -> Option<usize> {
    let end =
        (at..chars.len()).find(|&index| !is_string_char(chars[index]) && chars[index] != ';').unwrap_or(chars.len());
    let body = &chars[at..end];
    let fields = body.split(|&char| char == ';').collect::<Vec<_>>();
    let valid = body.is_empty()
        || (body[0] == ';' && fields[1..].iter().all(|field| !field.is_empty()))
        || (!fields[0].is_empty() && fields[0].iter().all(char::is_ascii_alphanumeric));
    if !valid {
        return None;
    }
    match &chars[end..] {
        ['\u{7}' | '\u{9c}', ..] => Some(end + 1),
        [ESC, '\\', ..] => Some(end + 2),
        _ => None,
    }
}

fn is_final_char(char: char) -> bool {
    matches!(char, '0'..='9' | 'A'..='P' | 'R'..='T' | 'Z' | 'c' | 'f'..='n' | 'q'..='u' | 'y' | '=' | '>' | '<' | '~')
}

fn digits(chars: &[char], at: usize, count: usize) -> bool {
    chars.get(at..at + count).is_some_and(|run| run.iter().all(char::is_ascii_digit))
}

/// `(?:\d{1,4}(?:;\d{0,4})*)?` then a final character, most digits first.
fn final_char_end(chars: &[char], at: usize) -> Option<usize> {
    (1..=4)
        .rev()
        .filter(|&count| digits(chars, at, count))
        .find_map(|count| fields_then_final_end(chars, at + count))
        .or_else(|| chars.get(at).copied().filter(|&char| is_final_char(char)).map(|_| at + 1))
}

/// `(?:;\d{0,4})*` then a final character, one more field first.
fn fields_then_final_end(chars: &[char], at: usize) -> Option<usize> {
    let more = match chars.get(at) {
        Some(';') => (0..=4)
            .rev()
            .filter(|&count| digits(chars, at + 1, count))
            .find_map(|count| fields_then_final_end(chars, at + 1 + count)),
        _ => None,
    };
    more.or_else(|| chars.get(at).copied().filter(|&char| is_final_char(char)).map(|_| at + 1))
}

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

/// Append `text` to `tail`, keeping at most its last `STDERR_TAIL_CHARS` UTF-16 units without splitting a character.
pub(crate) fn push_tail(tail: &mut String, text: &str) {
    tail.push_str(text);
    let mut units = 0;
    let kept = tail.char_indices().rev().take_while(|(_, char)| {
        units += char.len_utf16();
        units <= STDERR_TAIL_CHARS
    });
    let start = kept.last().map_or(tail.len(), |(index, _)| index);
    tail.drain(..start);
}

/// JavaScript's `trimEnd`, which also removes U+FEFF.
fn trim_end(line: &str) -> &str {
    line.trim_end_matches(|char: char| char.is_whitespace() || char == '\u{feff}')
}

/// `message` plus the last lines of `stderr`. The remote machine wrote that text, so terminal escapes and control
/// characters are removed.
pub(crate) fn with_stderr(message: &str, stderr: &str) -> String {
    let normalized = stderr.replace("\r\n", "\n").replace('\r', "\n");
    let text: String = strip_vt_control(&normalized)
        .chars()
        .filter(|&char| {
            let code = char as u32;
            char == '\n' || char == '\t' || (code >= 0x20 && !(0x7f..=0x9f).contains(&code))
        })
        .collect();
    let lines: Vec<&str> = text.split('\n').map(trim_end).filter(|line| !line.is_empty()).collect();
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
    fn counts_the_tail_in_utf16_units_without_splitting_a_character() {
        let mut tail = String::new();
        for _ in 0..3 {
            push_tail(&mut tail, &"\u{1f600}".repeat(500));
        }
        assert_eq!(tail, "\u{1f600}".repeat(1000));
        push_tail(&mut tail, "x");
        assert_eq!(tail, format!("{}x", "\u{1f600}".repeat(999)));
    }

    #[test]
    fn strips_what_nodes_strip_vt_control_characters_strips() {
        // Expected values from Node 24's `util.stripVTControlCharacters`.
        for (input, expected) in [
            // CSI
            ("\u{1b}[31mred\u{1b}[0m", "red"),
            ("\u{1b}[1;31mbold\u{1b}[22m", "bold"),
            ("\u{1b}[?25lhidden", "hidden"),
            ("\u{1b}[2J\u{1b}[Hhome", "home"),
            ("\u{1b}[12345", ""),
            ("\u{1b}[1;2;3;4;5mx", "x"),
            ("\u{1b}[;;H", ""),
            // OSC ended by BEL and by ST
            ("\u{1b}]0;title\u{7}ok", "ok"),
            ("\u{1b}]0;;bad\u{7}kept", "kept"),
            ("\u{1b}]8;;https://example.com/a?b=c\u{1b}\\link\u{1b}]8;;\u{1b}\\", "link"),
            // The 8-bit CSI and ST
            ("\u{9b}31mred\u{9b}0m", "red"),
            ("\u{9b}?25h!", "!"),
            ("\u{1b}]0;title\u{9c}ok", "ok"),
            // Other escapes, and an unterminated OSC read as a CSI-like sequence
            ("\u{1b}creset", "reset"),
            ("\u{1b}(Bascii", "ascii"),
            ("\u{1b}]0;no end", "o end"),
            // Text that stays
            ("plain text", "plain text"),
            ("a;b [1m 100% ~/path_x", "a;b [1m 100% ~/path_x"),
            ("\u{dc}berpr\u{fc}fung fehlgeschlagen \u{2717}", "\u{dc}berpr\u{fc}fung fehlgeschlagen \u{2717}"),
            ("trailing\u{1b}", "trailing\u{1b}"),
            ("\u{1b} mid", "\u{1b} mid"),
            ("\u{9c} alone", "\u{9c} alone"),
        ] {
            assert_eq!(strip_vt_control(input), expected, "{input:?}");
        }
    }

    #[test]
    fn strips_escape_sequences_and_keeps_the_message_without_printable_stderr() {
        assert_eq!(with_stderr("failed", " \n\u{7}\u{1b}[0m\n"), "failed");
        assert_eq!(with_stderr("failed", "\u{feff}\n"), "failed");
        assert_eq!(with_stderr("failed", "\u{1b}]0;title\u{7}ok\u{1b}[1;31m!\n"), "failed\nremote stderr:\nok!");
    }
}
