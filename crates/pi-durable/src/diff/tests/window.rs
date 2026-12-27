use super::patch::apply_patch;
use super::{DEFAULT_CONTEXT_LINES, EditDiff, TextReplacement, generate_diff_string, generate_unified_patch};

fn generate_edit_diff(path: &str, base: &str, new: &str, replacements: &[TextReplacement]) -> EditDiff {
    super::generate_windowed_edit_diff(path, base, new, replacements, DEFAULT_CONTEXT_LINES)
}

/// Small deterministic generator (mulberry32), using the high bits.
struct Mulberry32(u32);

impl Mulberry32 {
    fn next(&mut self, max: usize) -> usize {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let state = self.0;
        let mut t = (state ^ (state >> 15)).wrapping_mul(1 | state);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        (f64::from(t ^ (t >> 14)) / 4_294_967_296.0 * max as f64) as usize
    }
}

fn apply_replacements(content: &str, replacements: &[TextReplacement]) -> String {
    let mut result = String::new();
    let mut position = 0;
    for replacement in replacements {
        result += &content[position..replacement.match_index];
        result += &replacement.new_text;
        position = replacement.match_index + replacement.match_length;
    }
    result + &content[position..]
}

/// Random content and sorted, disjoint, non-empty replacements; `distinct` makes every line unique.
fn random_case(random: &mut Mulberry32, distinct: bool) -> (String, Vec<TextReplacement>, String) {
    let line_count = random.next(400);
    let lines: Vec<String> = (0..line_count)
        .map(|i| if distinct { format!("line {i}") } else { ["a", "b", "", "}"][random.next(4)].to_owned() })
        .collect();
    let content = lines.join("\n") + if random.next(2) == 0 { "\n" } else { "" };
    let mut replacements = Vec::new();
    let mut position = 0;
    let count = 1 + random.next(4);
    for i in 0..count {
        if position >= content.len() {
            break;
        }
        let match_index = position + random.next((content.len() - position).min(300));
        if match_index >= content.len() {
            break;
        }
        let match_length = 1 + random.next((content.len() - match_index).min(120));
        let new_lines: Vec<String> = (0..random.next(4)).map(|j| format!("new {i} {j}")).collect();
        let new_text = match random.next(3) {
            0 => String::new(),
            _ => new_lines.join("\n") + if random.next(2) == 0 { "\n" } else { "" },
        };
        replacements.push(TextReplacement { match_index, match_length, new_text });
        position = match_index + match_length;
    }
    let new_content = apply_replacements(&content, &replacements);
    (content, replacements, new_content)
}

#[test]
fn windowed_diff_matches_the_whole_file_diff_and_patch_when_lines_are_distinct() {
    let mut random = Mulberry32(1);
    for run in 0..2000 {
        let (content, replacements, new_content) = random_case(&mut random, true);
        if content == new_content {
            continue;
        }
        let (diff, first_changed_line) = generate_diff_string(&content, &new_content, DEFAULT_CONTEXT_LINES);
        let patch = generate_unified_patch("f.txt", &content, &new_content, DEFAULT_CONTEXT_LINES);
        assert_eq!(
            generate_edit_diff("f.txt", &content, &new_content, &replacements),
            EditDiff { diff, first_changed_line, patch },
            "run {run}"
        );
    }
}

#[test]
fn windowed_patch_applies_when_lines_repeat() {
    let mut random = Mulberry32(2);
    for run in 0..2000 {
        let (content, replacements, new_content) = random_case(&mut random, false);
        if content == new_content {
            continue;
        }
        let EditDiff { patch, .. } = generate_edit_diff("f.txt", &content, &new_content, &replacements);
        assert_eq!(apply_patch(&content, &patch).text, new_content, "run {run}");
    }
}

#[test]
fn windowed_diff_handles_a_replacement_of_many_lines() {
    let new_text = "x\n".repeat(150_000);
    let replacements = [TextReplacement { match_index: 0, match_length: 2, new_text: new_text.clone() }];
    let new = format!("{new_text}b\n");
    let EditDiff { patch, .. } = generate_edit_diff("f.txt", "a\nb\n", &new, &replacements);
    assert_eq!(apply_patch("a\nb\n", &patch).text, new);
}

#[test]
fn windowed_diff_of_a_small_change_in_a_20_mb_file_shows_only_the_change() {
    let half = format!("{}\n", "x".repeat(99)).repeat(100_000);
    let base = format!("{half}TARGET = 1\n{half}");
    let changed = format!("{half}TARGET = 2\n{half}");
    let replacement = TextReplacement { match_index: half.len(), match_length: 10, new_text: "TARGET = 2".into() };
    let EditDiff { diff, .. } = generate_edit_diff("big.txt", &base, &changed, &[replacement]);
    let changes: Vec<&str> = diff.split('\n').filter(|line| line.starts_with(['+', '-'])).collect();
    assert_eq!(changes.join("\n"), "-100001 TARGET = 1\n+100001 TARGET = 2");
}
