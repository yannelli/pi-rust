//! Keep only complete SGR and OSC 8 sequences. No cursor, image, or prompt controls.
pub(super) fn clean(input: &str) -> Result<String, String> {
    if input.len() > 1024 || input.contains(['\n', '\r']) {
        return Err("Expected a single line of at most 1024 bytes".into());
    }
    if !input.chars().any(char::is_control) {
        return Ok(input.to_owned());
    }
    let mut result = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if c != '\x1b' {
            if !c.is_control() {
                result.push(c);
            }
            continue;
        }
        let Some((_, kind)) = chars.next() else { break };
        match kind {
            '[' => {
                for (end, c) in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        if c == 'm'
                            && input[start + 2..end].bytes().all(|b| b.is_ascii_digit() || matches!(b, b';' | b':'))
                        {
                            result.push_str(&input[start..=end]);
                        }
                        break;
                    }
                }
            }
            ']' | 'P' | '_' | 'X' | '^' => {
                while let Some((end, c)) = chars.next() {
                    let length = if c == '\x07' {
                        1
                    } else if c == '\x1b' && chars.next_if(|(_, c)| *c == '\\').is_some() {
                        2
                    } else {
                        continue;
                    };
                    let payload = &input[start + 2..end];
                    if kind == ']'
                        && payload.strip_prefix("8;").is_some_and(|s| s.contains(';'))
                        && !payload.chars().any(char::is_control)
                    {
                        result.push_str(&input[start..end + length]);
                    }
                    break;
                }
            }
            _ => {}
        }
    }
    Ok(result)
}

#[test]
fn control_sequences_do_not_enter_the_document() {
    let line = "\x1b[1mA\x1b[0m\x1b]8;;https://a\x1b\\B\x1b]8;;\x07";
    let dirty = format!("{line}\x1b]133;A\x07\x1b_Gfoo\x1b\\\x1bPdata\x1b\\\x1b[2A\x1b[3J\t\x00");
    assert_eq!(clean(&dirty).unwrap(), line);
    assert!(clean("\ra").is_err());
    assert!(clean("a\n").is_err());
}
