//! User appearance settings: logo pixels and colors, wordmark, and startup header toggles.
//! They live in `<agent dir>/appearance.json`, outside the binary, so updates keep them.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, RwLock};

use pi_tui::colors::{Color, ColorValue, parse_color_value};
use serde::{Deserialize, Deserializer};

const DEFAULT_PIXELS: [&str; 4] = ["ttt.", "l.t.", "ll.r", "l..r"];
/// The default logo's top bar (rust orange), left leg (oxide), and right leg (copper).
const DEFAULT_COLORS: [(char, Color); 3] = [
    ('t', Color::Rgb { r: 222.0, g: 94.0, b: 40.0 }),
    ('l', Color::Rgb { r: 163.0, g: 59.0, b: 26.0 }),
    ('r', Color::Rgb { r: 230.0, g: 152.0, b: 79.0 }),
];
const MAX_LOGO_ROWS: usize = 8;
const MAX_LOGO_WIDTH: usize = 16;
const MAX_WORDMARK_CHARS: usize = 32;

/// The logo as rows of equal width; `None` is transparent.
#[derive(Debug, Clone, PartialEq)]
pub struct LogoAppearance {
    pub pixels: Vec<Vec<Option<Color>>>,
}

impl LogoAppearance {
    /// Width in terminal cells.
    pub fn width(&self) -> usize {
        self.pixels.first().map_or(0, Vec::len)
    }

    /// Number of terminal lines the half-block renderer produces.
    pub fn line_count(&self) -> usize {
        self.pixels.len().div_ceil(2)
    }
}

/// Text fallback for Apple Terminal and for first-time setup when the pixel logo is unsupported.
#[derive(Debug, Clone, PartialEq)]
pub struct WordmarkAppearance {
    pub text: String,
    /// The color of the first character, and the color of the rest.
    pub colors: [Color; 2],
}

/// Built-in startup header switches.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct HeaderAppearance {
    #[serde(deserialize_with = "shown_by_default")]
    pub show_logo: bool,
    #[serde(deserialize_with = "shown_by_default")]
    pub show_version: bool,
    #[serde(deserialize_with = "shown_by_default")]
    pub show_hints: bool,
}

/// `null` is the same as an omitted field, here and in the other fields of the file.
fn shown_by_default<'de, D: Deserializer<'de>>(value: D) -> Result<bool, D::Error> {
    Ok(Option::deserialize(value)?.unwrap_or(true))
}

impl Default for HeaderAppearance {
    fn default() -> Self {
        Self { show_logo: true, show_version: true, show_hints: true }
    }
}

/// The resolved appearance. Defaults match the built-in look.
#[derive(Debug, Clone, PartialEq)]
pub struct Appearance {
    pub logo: LogoAppearance,
    pub wordmark: WordmarkAppearance,
    pub header: HeaderAppearance,
}

impl Default for Appearance {
    fn default() -> Self {
        resolve(RawAppearance::default()).expect("the built-in appearance is valid")
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawAppearance {
    #[serde(rename = "$schema")]
    _schema: Option<String>,
    logo: Option<RawLogo>,
    wordmark: Option<RawWordmark>,
    header: Option<HeaderAppearance>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawLogo {
    pixels: Option<Vec<String>>,
    colors: Option<BTreeMap<String, ColorValue>>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawWordmark {
    text: Option<String>,
    colors: Option<Vec<ColorValue>>,
}

fn is_transparent(ch: char) -> bool {
    ch == '.' || ch.is_whitespace()
}

/// The default colors with those of `logo.colors` over them.
fn logo_colors(custom: &BTreeMap<String, ColorValue>) -> Result<BTreeMap<char, Color>, String> {
    let mut colors = BTreeMap::from(DEFAULT_COLORS);
    for (key, value) in custom {
        let mut chars = key.chars();
        let (Some(ch), None) = (chars.next(), chars.next()) else {
            return Err(format!("logo.colors key {key:?} must be one character"));
        };
        if is_transparent(ch) {
            return Err(format!("logo.colors key {key:?} cannot be '.' or whitespace"));
        }
        colors.insert(ch, parse_color_value(value).map_err(|error| format!("logo.colors.{key}: {error}"))?);
    }
    Ok(colors)
}

fn resolve_logo(rows: &[String], colors: &BTreeMap<char, Color>) -> Result<LogoAppearance, String> {
    if rows.is_empty() {
        return Err("logo.pixels must contain at least one row; set header.showLogo to false to hide it".into());
    }
    if rows.len() > MAX_LOGO_ROWS {
        return Err(format!("logo.pixels has {} rows; at most {MAX_LOGO_ROWS} are supported", rows.len()));
    }
    let widths: Vec<usize> = rows.iter().map(|row| row.chars().count()).collect();
    let width = widths[0];
    if !(1..=MAX_LOGO_WIDTH).contains(&width) {
        return Err(format!("logo.pixels rows must be 1 to {MAX_LOGO_WIDTH} columns wide, got {width}"));
    }
    if let Some(row) = widths.iter().position(|columns| *columns != width) {
        return Err(format!("logo.pixels row {} has {} columns, expected {width}", row + 1, widths[row]));
    }
    let pixel = |row: usize, column: usize, ch: char| match colors.get(&ch) {
        _ if is_transparent(ch) => Ok(None),
        Some(color) => Ok(Some(*color)),
        None => Err(format!(
            "logo.pixels uses {ch:?} at row {}, column {}, but logo.colors has no color for it",
            row + 1,
            column + 1
        )),
    };
    let pixels = rows
        .iter()
        .enumerate()
        .map(|(row, text)| text.chars().enumerate().map(|(column, ch)| pixel(row, column, ch)).collect())
        .collect::<Result<_, _>>()?;
    Ok(LogoAppearance { pixels })
}

/// Without `wordmark.colors`, the wordmark takes the logo's `t` and `r`.
fn resolve_wordmark(raw: RawWordmark, logo_colors: &BTreeMap<char, Color>) -> Result<WordmarkAppearance, String> {
    let text = raw.text.unwrap_or_else(|| "Pi".into());
    let length = text.chars().count();
    if length == 0 {
        return Err("wordmark.text must not be empty".into());
    }
    if length > MAX_WORDMARK_CHARS {
        return Err(format!("wordmark.text has {length} characters; at most {MAX_WORDMARK_CHARS} are supported"));
    }
    if text.chars().any(char::is_control) {
        return Err("wordmark.text must not contain control characters".into());
    }
    let color = |values: &[ColorValue], index: usize| {
        parse_color_value(&values[index]).map_err(|error| format!("wordmark.colors[{index}]: {error}"))
    };
    let colors = match raw.colors.as_deref() {
        None => [logo_colors[&'t'], logo_colors[&'r']],
        Some(values @ [_]) => [color(values, 0)?; 2],
        Some(values @ [_, _]) => [color(values, 0)?, color(values, 1)?],
        Some(_) => return Err("wordmark.colors must have one or two colors".into()),
    };
    Ok(WordmarkAppearance { text, colors })
}

fn resolve(raw: RawAppearance) -> Result<Appearance, String> {
    let logo = raw.logo.unwrap_or_default();
    let colors = logo_colors(&logo.colors.unwrap_or_default())?;
    let rows = logo.pixels.unwrap_or_else(|| DEFAULT_PIXELS.map(String::from).to_vec());
    Ok(Appearance {
        logo: resolve_logo(&rows, &colors)?,
        wordmark: resolve_wordmark(raw.wordmark.unwrap_or_default(), &colors)?,
        header: raw.header.unwrap_or_default(),
    })
}

/// Parse the contents of `appearance.json`. Omitted fields keep their defaults.
pub fn parse_appearance(text: &str) -> Result<Appearance, String> {
    resolve(serde_json::from_str(text).map_err(|error| error.to_string())?)
}

/// Read and validate an appearance file; a missing or empty file gives the defaults.
fn load_from_path(path: &Path) -> Result<Appearance, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error.to_string()),
    };
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() { Ok(Appearance::default()) } else { parse_appearance(text) }
}

static CURRENT: LazyLock<RwLock<Arc<Appearance>>> = LazyLock::new(Default::default);

/// The active appearance.
pub fn current() -> Arc<Appearance> {
    CURRENT.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

pub(crate) fn set_current(appearance: Appearance) {
    *CURRENT.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::new(appearance);
}

/// Load `<agent dir>/appearance.json` into the process-wide appearance. A missing file resets
/// to the defaults; an invalid file keeps the previous appearance and returns the diagnostic.
pub fn init(agent_dir: &Path) -> Result<(), String> {
    let path = crate::config::appearance_path(agent_dir);
    let invalid = |message| format!("Invalid appearance file {}: {message}", path.display());
    set_current(load_from_path(&path).map_err(invalid)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Option<Color> = Some(Color::Rgb { r: 255.0, g: 0.0, b: 0.0 });
    const GRAY: Color = Color::Rgb { r: 248.0, g: 248.0, b: 248.0 };

    #[test]
    fn defaults_match_the_builtin_look() {
        let appearance = Appearance::default();
        let [t, l, r] = DEFAULT_COLORS.map(|(_, color)| Some(color));
        let rows = [[t, t, t, None], [l, None, t, None], [l, l, None, r], [l, None, None, r]];
        assert_eq!(appearance.logo.pixels, rows.map(Vec::from));
        assert_eq!(appearance.logo.width(), 4);
        assert_eq!(appearance.logo.line_count(), 2);
        assert_eq!(appearance.wordmark.text, "Pi");
        assert_eq!(appearance.header, HeaderAppearance { show_logo: true, show_version: true, show_hints: true });
        let nulls = [
            r#"{"$schema":null,"logo":null,"wordmark":null,"header":null}"#,
            r#"{"logo":{"pixels":null,"colors":null},"wordmark":{"text":null,"colors":null}}"#,
            r#"{"header":{"showLogo":null,"showVersion":null,"showHints":null}}"#,
        ];
        for text in ["{}"].into_iter().chain(nulls) {
            assert_eq!(parse_appearance(text).unwrap(), appearance, "{text}");
        }
    }

    #[test]
    fn partial_fields_keep_the_defaults() {
        let appearance = parse_appearance(r##"{"logo":{"colors":{"t":"#f8f8f8"}}}"##).unwrap();
        let defaults = Appearance::default();
        assert_eq!(appearance.logo.pixels[0], [Some(GRAY), Some(GRAY), Some(GRAY), None]);
        assert_eq!(appearance.logo.pixels[3], defaults.logo.pixels[3]);
        assert_eq!(appearance.wordmark.colors, [GRAY, defaults.wordmark.colors[1]]);
    }

    #[test]
    fn custom_pixels_accept_rgb_palette_indices_and_oklch() {
        let appearance = parse_appearance(
            r##"{
                "logo": {
                    "pixels": ["a.", ".b", "ab"],
                    "colors": {"a": "#ff0000", "b": 42}
                },
                "wordmark": {"text": "Hi", "colors": ["#000", "oklch(100% 0 0)"]},
                "header": {"showLogo": false, "showVersion": false, "showHints": false}
            }"##,
        )
        .unwrap();
        let palette = Some(Color::Indexed(42));
        assert_eq!(appearance.logo.pixels, [[RED, None], [None, palette], [RED, palette]].map(Vec::from));
        assert_eq!(appearance.logo.line_count(), 2);
        assert_eq!(appearance.logo.width(), 2);
        assert_eq!(appearance.wordmark.text, "Hi");
        assert_ne!(appearance.wordmark.colors[0], appearance.wordmark.colors[1]);
        assert_eq!(appearance.header, HeaderAppearance { show_logo: false, show_version: false, show_hints: false });
    }

    #[test]
    fn rejects_invalid_logo_and_wordmark_shapes() {
        let cases = [
            (r#"{"logo":{"pixels":[]}}"#, "logo.pixels must contain at least one row"),
            (r#"{"logo":{"pixels":["ab","c"]}}"#, "logo.pixels row 2 has 1 columns, expected 2"),
            (r#"{"logo":{"pixels":["x"]}}"#, "logo.pixels uses 'x' at row 1, column 1"),
            (r##"{"logo":{"colors":{"xy":"#fff"}}}"##, "logo.colors key \"xy\" must be one character"),
            (r##"{"logo":{"colors":{".":"#fff"}}}"##, "cannot be '.' or whitespace"),
            (r##"{"logo":{"colors":{" ":"#fff"}}}"##, "cannot be '.' or whitespace"),
            (r##"{"logo":{"colors":{"t":"not a color"}}}"##, "logo.colors.t: Invalid color value"),
            (r#"{"logo":{"pixels":["a","b","c","d","e","f","g","h","i"]}}"#, "at most 8"),
            (r#"{"logo":{"pixels":["aaaaaaaaaaaaaaaaa"]}}"#, "1 to 16 columns wide"),
            (r#"{"wordmark":{"text":""}}"#, "wordmark.text must not be empty"),
            (r#"{"wordmark":{"text":"a\nb"}}"#, "wordmark.text must not contain control characters"),
            (r#"{"wordmark":{"text":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}"#, "at most 32"),
            (r#"{"wordmark":{"colors":[]}}"#, "wordmark.colors must have one or two colors"),
            (r##"{"wordmark":{"colors":["#000","#fff","#f00"]}}"##, "wordmark.colors must have one or two colors"),
            (r#"{"header":{"unknown":true}}"#, "unknown field `unknown`"),
        ];
        for (text, expected) in cases {
            let error = parse_appearance(text).unwrap_err();
            assert!(error.contains(expected), "{text}: {error}");
        }
    }

    #[test]
    fn missing_and_empty_files_are_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("appearance.json");
        assert_eq!(load_from_path(&path).unwrap(), Appearance::default());
        std::fs::write(&path, "  \n").unwrap();
        assert_eq!(load_from_path(&path).unwrap(), Appearance::default());
        std::fs::write(&path, "\u{feff}").unwrap();
        assert_eq!(load_from_path(&path).unwrap(), Appearance::default());
        std::fs::write(&path, "\u{feff}{\"logo\":{\"pixels\":[\"a\"],\"colors\":{\"a\":\"#ff0000\"}}}").unwrap();
        assert_eq!(load_from_path(&path).unwrap().logo.pixels, [[RED]]);
        std::fs::write(&path, r#"{"logo":{"pixels":["x"]}}"#).unwrap();
        assert!(load_from_path(&path).unwrap_err().starts_with("logo.pixels uses 'x'"));
    }

    #[test]
    fn init_loads_the_agent_file_and_keeps_the_previous_appearance_on_error() {
        let _guard = crate::theme::tests::global_state();
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(current().as_ref(), &Appearance::default());
        std::fs::write(dir.path().join("appearance.json"), r#"{"header":{"showVersion":false}}"#).unwrap();
        init(dir.path()).unwrap();
        assert!(!current().header.show_version);
        std::fs::write(dir.path().join("appearance.json"), "{").unwrap();
        let error = init(dir.path()).unwrap_err();
        let path = dir.path().join("appearance.json");
        assert!(error.starts_with(&format!("Invalid appearance file {}: ", path.display())), "{error}");
        assert!(!current().header.show_version, "an invalid reload keeps the last good appearance");
        std::fs::remove_file(dir.path().join("appearance.json")).unwrap();
        init(dir.path()).unwrap();
        assert_eq!(current().as_ref(), &Appearance::default(), "a missing file resets to the defaults");
    }
}
