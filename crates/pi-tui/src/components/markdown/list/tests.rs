use regex::Regex;

use super::{ItemMarker, match_list_item};

/// The regex marked builds for the list of `bullet`, which `match_list_item` replaces.
fn item_regex(bullet: &str) -> Regex {
    let marker =
        if bullet.len() > 1 { format!(r"[0-9]{{1,9}}\{}", &bullet[bullet.len() - 1..]) } else { format!(r"\{bullet}") };
    Regex::new(&format!(r"^( {{0,3}}{marker})((?:[\t ][^\n]*)?(?:\n|$))")).expect("regex")
}

fn marker(bullet: &str) -> ItemMarker {
    let last = *bullet.as_bytes().last().expect("bullet");
    if bullet.len() > 1 { ItemMarker::Ordered(last) } else { ItemMarker::Bullet(last) }
}

fn check(bullet: &str, regex: &Regex, src: &str) {
    let expected = regex.captures(src).map(|cap| (cap.get(1).unwrap().as_str(), cap.get(2).unwrap().as_str()));
    assert_eq!(match_list_item(src, &marker(bullet)), expected, "{bullet:?} on {src:?}");
}

#[test]
fn matches_list_items_like_the_item_regex() {
    const ALPHABET: [char; 11] = [' ', '\t', '\n', '-', '+', '*', '1', '0', '.', ')', 'é'];
    for bullet in ["-", "+", "*", "1.", "2)"] {
        let regex = item_regex(bullet);
        let mut sources = vec![String::new()];
        for _ in 0..5 {
            let longer: Vec<String> =
                sources.iter().flat_map(|src| ALPHABET.iter().map(move |c| format!("{src}{c}"))).collect();
            for src in &longer {
                check(bullet, &regex, src);
            }
            sources = longer;
        }
    }
}

#[test]
fn matches_ordered_markers_of_up_to_nine_digits() {
    let regex = item_regex("1.");
    for src in ["123456789. a", "1234567890. a", "   12. a\nb", "    1. a", "01) a", "1.", "1.a", "1.\n\n2."] {
        check("1.", &regex, src);
    }
}
