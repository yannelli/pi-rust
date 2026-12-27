//! Fuzzy matching: a query matches when all its characters appear in order in the text.
//! Lower scores are better. Positions are counted in UTF-16 code units to keep upstream scores.

use std::cmp::Ordering;

use crate::utils::{is_js_whitespace, js_trim};

/// Result of [`fuzzy_match`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FuzzyMatch {
    /// True when every query character was found in order.
    pub matches: bool,
    /// Match quality; lower is better. Zero when there is no match.
    pub score: f64,
}

const NO_MATCH: FuzzyMatch = FuzzyMatch { matches: false, score: 0.0 };

fn is_boundary_unit(unit: u16) -> bool {
    char::from_u32(u32::from(unit)).is_some_and(|c| is_js_whitespace(c) || matches!(c, '-' | '_' | '.' | '/' | ':'))
}

fn score_positions(text: &[u16], positions: &[usize]) -> f64 {
    let mut score = 0.0;
    // Starts at -1 like upstream, so a first match at index 0 also counts as consecutive.
    let mut last_match: isize = -1;
    let mut consecutive = 0u32;
    for &i in positions {
        if last_match == i as isize - 1 {
            // Reward consecutive matches.
            consecutive += 1;
            score -= f64::from(consecutive) * 5.0;
        } else {
            consecutive = 0;
            if last_match >= 0 {
                // Penalize gaps.
                score += (i as isize - last_match - 1) as f64 * 2.0;
            }
        }
        if i == 0 || is_boundary_unit(text[i - 1]) {
            score -= 10.0;
        }
        // Slight penalty for later matches.
        score += i as f64 * 0.1;
        last_match = i as isize;
    }
    score
}

fn find_units(text: &[u16], query: &[u16], from: usize) -> Option<usize> {
    text.get(from..)?.windows(query.len()).position(|window| window == query).map(|offset| from + offset)
}

/// Greedy alignment from `start`: each query character at its first occurrence after the previous one.
/// Fills `positions` and returns false when a character is missing.
fn align_from(query: &[u16], text: &[u16], start: usize, positions: &mut Vec<usize>) -> bool {
    let mut next = start;
    let mut k = 0;
    while k < query.len() {
        // A surrogate pair is one character, like JavaScript's `for...of`.
        let len =
            if (0xd800..0xdc00).contains(&query[k]) && query.get(k + 1).is_some_and(|u| (0xdc00..0xe000).contains(u)) {
                2
            } else {
                1
            };
        let Some(i) = find_units(text, &query[k..k + len], next) else {
            return false;
        };
        positions.push(i);
        next = i + 1;
        k += len;
    }
    true
}

/// The query's leading run of ASCII letters or digits.
fn leading_run(query: &[u16]) -> &[u16] {
    let run = |test: fn(&u8) -> bool| query.iter().take_while(|&&u| u8::try_from(u).is_ok_and(|b| test(&b))).count();
    let letters = run(u8::is_ascii_lowercase);
    &query[..if letters > 0 { letters } else { run(u8::is_ascii_digit) }]
}

fn match_query(query: &[u16], text: &[u16]) -> FuzzyMatch {
    if query.is_empty() {
        return FuzzyMatch { matches: true, score: 0.0 };
    }
    if query.len() > text.len() {
        return NO_MATCH;
    }

    let mut positions = Vec::with_capacity(query.len());
    if !align_from(query, text, 0, &mut positions) {
        return NO_MATCH;
    }
    let mut score = score_positions(text, &positions);

    // The greedy alignment can also take the letters of a word followed by a version from unrelated words,
    // e.g. "opus55" in "anthropic anthropic/claude-opus-5-5" takes o, p from "anthropic" and u from "claude",
    // so it scores worse than "claude-sonnet-5-5". Also align from every occurrence of the query's leading
    // run of letters or digits ("opus").
    let lead = leading_run(query);
    if lead.len() > 1 && lead.len() < query.len() {
        let mut anchored = Vec::with_capacity(query.len());
        let mut start = find_units(text, lead, 0);
        while let Some(at) = start {
            anchored.clear();
            if !align_from(query, text, at, &mut anchored) {
                break;
            }
            score = score.min(score_positions(text, &anchored));
            start = find_units(text, lead, at + 1);
        }
    }

    // The greedy alignment can scatter the query over an earlier, unrelated part of the text
    // ("opus" takes o, p, u from "openrouter"), so also score every contiguous occurrence.
    let mut start = find_units(text, query, 0);
    while let Some(at) = start {
        for (k, position) in positions.iter_mut().enumerate() {
            *position = at + k;
        }
        score = score.min(score_positions(text, &positions));
        start = find_units(text, query, at + 1);
    }

    if query == text {
        score -= 100.0;
    }
    FuzzyMatch { matches: true, score }
}

/// Splits `letters+digits` or `digits+letters` (ASCII lowercase) and returns the halves swapped.
fn swapped_alphanumeric(query: &str) -> Option<String> {
    let split = query.find(|c: char| c.is_ascii_digit() != query.starts_with(|d: char| d.is_ascii_digit()))?;
    let (head, tail) = query.split_at(split);
    let letters = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase());
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if (letters(head) && digits(tail)) || (digits(head) && letters(tail)) {
        Some(format!("{tail}{head}"))
    } else {
        None
    }
}

/// Matches `query` against `text` case-insensitively. Also tries `codex52` as `52codex` and the reverse,
/// and keeps the swapped query when it scores better.
pub fn fuzzy_match(query: &str, text: &str) -> FuzzyMatch {
    let query_lower = query.to_lowercase();
    let text_lower: Vec<u16> = text.to_lowercase().encode_utf16().collect();
    let query_units: Vec<u16> = query_lower.encode_utf16().collect();

    let primary = match_query(&query_units, &text_lower);

    // Also try the swapped query when the query matches: in a long text it nearly always matches
    // somewhere, e.g. "55opus" takes 5, 5 from "sonnet-5-5" and o, p, u, s from the words after it.
    let Some(swapped) = swapped_alphanumeric(&query_lower) else {
        return primary;
    };
    let swapped_units: Vec<u16> = swapped.encode_utf16().collect();
    let swapped_match = match_query(&swapped_units, &text_lower);
    if !swapped_match.matches {
        return primary;
    }
    let swapped_score = swapped_match.score + 5.0;
    if primary.matches && primary.score <= swapped_score {
        return primary;
    }
    FuzzyMatch { matches: true, score: swapped_score }
}

/// Keeps items whose text matches every whitespace- or slash-separated query token, best first.
/// Items with equal scores keep their input order. A blank query returns `items` unchanged.
pub fn fuzzy_filter<T, F>(items: Vec<T>, query: &str, get_text: F) -> Vec<T>
where
    F: Fn(&T) -> &str,
{
    let trimmed = js_trim(query);
    let tokens: Vec<&str> =
        trimmed.split(|c: char| is_js_whitespace(c) || c == '/').filter(|t| !t.is_empty()).collect();
    if tokens.is_empty() {
        return items;
    }

    let mut results: Vec<(T, f64)> = Vec::new();
    for item in items {
        let total = {
            let text = get_text(&item);
            tokens.iter().try_fold(0.0, |total, token| {
                let result = fuzzy_match(token, text);
                result.matches.then_some(total + result.score)
            })
        };
        if let Some(total) = total {
            results.push((item, total));
        }
    }
    results.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(Ordering::Equal));
    results.into_iter().map(|(item, _)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_letter_digit_queries() {
        assert_eq!(swapped_alphanumeric("codex52").as_deref(), Some("52codex"));
        assert_eq!(swapped_alphanumeric("52codex").as_deref(), Some("codex52"));
        assert_eq!(swapped_alphanumeric("codex"), None);
        assert_eq!(swapped_alphanumeric("a1b"), None);
        assert_eq!(swapped_alphanumeric("A1"), None);
    }

    #[test]
    fn scores_like_upstream() {
        assert_eq!(fuzzy_match("ab", "ab"), FuzzyMatch { matches: true, score: -10.0 - 5.0 - 10.0 + 0.1 - 100.0 });
        assert_eq!(fuzzy_match("e", "eox"), FuzzyMatch { matches: true, score: -15.0 });
        assert_eq!(fuzzy_match("fb", "foo-bar"), FuzzyMatch { matches: true, score: -5.0 - 10.0 + 6.0 - 10.0 + 0.4 });
    }
}
