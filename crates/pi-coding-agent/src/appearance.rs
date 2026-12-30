//! User appearance settings: logo pixels and colors, wordmark, and startup header toggles.
//! They live in `<agent dir>/appearance.json`, outside the binary, so updates keep them.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, RwLock};

use pi_tui::colors::{Color, ColorValue, parse_color_value, rgb_color};
use serde::Deserialize;

const DEFAULT_PIXELS: [&str; 4] = ["ttt.", "l.t.", "ll.r", "l..r"];
const MAX_LOGO_ROWS: usize = 8;
const MAX_LOGO_WIDTH: usize = 16;
const MAX_WORDMARK_CHARS: usize = 32;

/// Logo pixel colors: the glyph's top bar, left leg, and right leg. Defaults keep pi-rust's
/// rust tones.
#[derive(Debug, Clone, PartialEq)]
pub struct LogoAppearance {
    /// One string per pixel row. `.` and whitespace are transparent; other characters index `colors`.
    pub pixels: Vec<String>,
    /// A color for each pixel character.
    pub colors: BTreeMap<char, Color>,
}

impl LogoAppearance {
    /// Number of terminal lines the half-block renderer produces.
    pub fn line_count(&self) -> usize {
        self.pixels.len().div_ceil(2)
    }

    /// Width in terminal cells.
    pub fn width(&self) -> usize {
        self.pixels.first().map_or(0, |row| row.chars().count())
    }

    /// The color of the pixel at `column`, `row`, or `None` when it is transparent.
    pub fn pixel(&self, column: usize, row: usize) -> Option<Color> {
        let ch = self.pixels.get(row)?.chars().nth(column)?;
        if ch == '.' || ch.is_whitespace() { None } else { self.colors.get(&ch).copied() }
    }
}

/// Text fallback for Apple Terminal and for first-time setup when the pixel logo is unsupported.
#[derive(Debug, Clone, PartialEq)]
pub struct WordmarkAppearance {
    pub text: String,
    /// One color for every character, or two: the first character gets the first color and the
    /// rest the second.
    pub colors: Vec<Color>,
}

/// Built-in startup header switches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderAppearance {
    pub show_logo: bool,
    pub show_version: bool,
    pub show_hints: bool,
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
        let colors = default_logo_colors();
        let wordmark_colors = default_wordmark_colors(&colors);
        Self {
            logo: LogoAppearance { pixels: DEFAULT_PIXELS.iter().map(|row| (*row).to_string()).collect(), colors },
            wordmark: WordmarkAppearance { text: "Pi".to_string(), colors: wordmark_colors },
            header: HeaderAppearance { show_logo: true, show_version: true, show_hints: true },
        }
    }
}

/// An `appearance.json` that could not be read or parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppearanceError {
    pub path: PathBuf,
    pub message: String,
}

impl AppearanceError {
    /// Startup diagnostic text.
    pub fn diagnostic(&self) -> String {
        format!("Invalid appearance file {}: {}", self.path.display(), self.message)
    }
}

impl fmt::Display for AppearanceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.diagnostic())
    }
}

impl std::error::Error for AppearanceError {}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawAppearance {
    #[serde(rename = "$schema")]
    #[allow(dead_code)]
    schema: Option<String>,
    logo: Option<RawLogo>,
    wordmark: Option<RawWordmark>,
    header: Option<RawHeader>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawLogo {
    pixels: Option<Vec<String>>,
    colors: Option<BTreeMap<String, ColorValue>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawWordmark {
    text: Option<String>,
    colors: Option<Vec<ColorValue>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawHeader {
    show_logo: Option<bool>,
    show_version: Option<bool>,
    show_hints: Option<bool>,
}

fn default_color(r: f64, g: f64, b: f64) -> Color {
    rgb_color(r, g, b).expect("default logo colors are in range")
}

fn default_logo_colors() -> BTreeMap<char, Color> {
    BTreeMap::from([
        ('t', default_color(222.0, 94.0, 40.0)),
        ('l', default_color(163.0, 59.0, 26.0)),
        ('r', default_color(230.0, 152.0, 79.0)),
    ])
}

fn default_wordmark_colors(logo_colors: &BTreeMap<char, Color>) -> Vec<Color> {
    let fallback = default_logo_colors();
    let first = logo_colors.get(&'t').or_else(|| fallback.get(&'t')).copied().expect("default t color");
    let second = logo_colors.get(&'r').or_else(|| fallback.get(&'r')).copied().expect("default r color");
    vec![first, second]
}

fn validate_pixels(pixels: &[String], colors: &BTreeMap<char, Color>) -> Result<(), String> {
    if pixels.is_empty() {
        return Err("logo.pixels must contain at least one row; set header.showLogo to false to hide it".into());
    }
    if pixels.len() > MAX_LOGO_ROWS {
        return Err(format!("logo.pixels has {} rows; at most {MAX_LOGO_ROWS} are supported", pixels.len()));
    }
    let width = pixels[0].chars().count();
    if width == 0 || width > MAX_LOGO_WIDTH {
        return Err(format!("logo.pixels rows must be 1 to {MAX_LOGO_WIDTH} columns wide, got {width}"));
    }
    for (row_index, row) in pixels.iter().enumerate() {
        let columns = row.chars().count();
        if columns != width {
            return Err(format!("logo.pixels row {} has {columns} columns, expected {width}", row_index + 1));
        }
    }
    for (row_index, row) in pixels.iter().enumerate() {
        for (column, ch) in row.chars().enumerate() {
            if ch == '.' || ch.is_whitespace() {
                continue;
            }
            if !colors.contains_key(&ch) {
                return Err(format!(
                    "logo.pixels uses {ch:?} at row {}, column {}, but logo.colors has no color for it",
                    row_index + 1,
                    column + 1
                ));
            }
        }
    }
    Ok(())
}

fn parse_color_map(colors: Option<&BTreeMap<String, ColorValue>>) -> Result<BTreeMap<char, Color>, String> {
    let mut resolved = default_logo_colors();
    let Some(colors) = colors else { return Ok(resolved) };
    for (key, value) in colors {
        let mut chars = key.chars();
        let ch = chars.next().ok_or_else(|| "logo.colors keys must be one character".to_string())?;
        if chars.next().is_some() {
            return Err(format!("logo.colors key {key:?} must be one character"));
        }
        if ch == '.' || ch.is_whitespace() {
            return Err(format!("logo.colors key {key:?} cannot be '.' or whitespace"));
        }
        let color = parse_color_value(value).map_err(|error| format!("logo.colors.{key}: {error}"))?;
        resolved.insert(ch, color);
    }
    Ok(resolved)
}

/// Parse the contents of `appearance.json`. Omitted fields keep their defaults.
pub fn parse_appearance(text: &str) -> Result<Appearance, String> {
    let text = text.trim_start_matches('\u{feff}');
    let raw: RawAppearance = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let logo_colors = parse_color_map(raw.logo.as_ref().and_then(|logo| logo.colors.as_ref()))?;
    let pixels = match raw.logo.as_ref().and_then(|logo| logo.pixels.as_ref()) {
        Some(pixels) => pixels.clone(),
        None => DEFAULT_PIXELS.iter().map(|row| (*row).to_string()).collect(),
    };
    validate_pixels(&pixels, &logo_colors)?;

    let defaults = Appearance::default();
    let wordmark = match raw.wordmark {
        Some(wordmark) => {
            let text = wordmark.text.unwrap_or(defaults.wordmark.text);
            let length = text.chars().count();
            if length == 0 {
                return Err("wordmark.text must not be empty".into());
            }
            if length > MAX_WORDMARK_CHARS {
                return Err(format!(
                    "wordmark.text has {length} characters; at most {MAX_WORDMARK_CHARS} are supported"
                ));
            }
            if text.chars().any(char::is_control) {
                return Err("wordmark.text must not contain control characters".into());
            }
            let colors = match wordmark.colors {
                Some(values) => {
                    if values.is_empty() || values.len() > 2 {
                        return Err("wordmark.colors must have one or two colors".into());
                    }
                    values
                        .iter()
                        .enumerate()
                        .map(|(index, value)| {
                            parse_color_value(value).map_err(|error| format!("wordmark.colors[{index}]: {error}"))
                        })
                        .collect::<Result<Vec<_>, _>>()?
                }
                None => default_wordmark_colors(&logo_colors),
            };
            WordmarkAppearance { text, colors }
        }
        None => WordmarkAppearance { text: defaults.wordmark.text, colors: default_wordmark_colors(&logo_colors) },
    };

    let header = match raw.header {
        Some(header) => HeaderAppearance {
            show_logo: header.show_logo.unwrap_or(true),
            show_version: header.show_version.unwrap_or(true),
            show_hints: header.show_hints.unwrap_or(true),
        },
        None => defaults.header,
    };

    Ok(Appearance { logo: LogoAppearance { pixels, colors: logo_colors }, wordmark, header })
}

/// Read and validate an appearance file; a missing or empty file gives the defaults.
pub fn load_from_path(path: &Path) -> Result<Appearance, AppearanceError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Appearance::default()),
        Err(error) => {
            return Err(AppearanceError { path: path.to_path_buf(), message: error.to_string() });
        }
    };
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Ok(Appearance::default());
    }
    parse_appearance(text).map_err(|message| AppearanceError { path: path.to_path_buf(), message })
}

static CURRENT: LazyLock<RwLock<Arc<Appearance>>> = LazyLock::new(|| RwLock::new(Arc::new(Appearance::default())));

/// The active appearance.
pub fn current() -> Arc<Appearance> {
    CURRENT.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

pub(crate) fn set_current(appearance: Appearance) {
    *CURRENT.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::new(appearance);
}

#[cfg(test)]
pub(crate) fn reset() {
    set_current(Appearance::default());
}

/// Load `<agent dir>/appearance.json` into the process-wide appearance. A missing file resets
/// to the defaults; an invalid file keeps the previous appearance and returns the error.
pub fn init(agent_dir: &Path) -> Result<(), AppearanceError> {
    let appearance = load_from_path(&crate::config::appearance_path(agent_dir))?;
    set_current(appearance);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_builtin_look() {
        let appearance = Appearance::default();
        assert_eq!(appearance.logo.pixels, ["ttt.", "l.t.", "ll.r", "l..r"]);
        assert_eq!(appearance.logo.width(), 4);
        assert_eq!(appearance.logo.line_count(), 2);
        assert_eq!(appearance.wordmark.text, "Pi");
        assert_eq!(appearance.header, HeaderAppearance { show_logo: true, show_version: true, show_hints: true });
        assert_eq!(parse_appearance("{}").unwrap(), appearance);
    }

    #[test]
    fn partial_fields_keep_the_defaults() {
        let appearance = parse_appearance(r##"{"logo":{"colors":{"t":"#f8f8f8"}}}"##).unwrap();
        assert_eq!(appearance.logo.pixels, Appearance::default().logo.pixels);
        assert_eq!(appearance.logo.colors[&'t'], rgb_color(248.0, 248.0, 248.0).unwrap());
        assert_eq!(appearance.logo.colors[&'l'], Appearance::default().logo.colors[&'l']);
        assert_eq!(appearance.wordmark.colors[0], rgb_color(248.0, 248.0, 248.0).unwrap());
        assert_eq!(appearance.wordmark.colors[1], Appearance::default().wordmark.colors[1]);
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
        assert_eq!(appearance.logo.pixels, ["a.", ".b", "ab"]);
        assert_eq!(appearance.logo.line_count(), 2);
        assert_eq!(appearance.logo.width(), 2);
        assert_eq!(appearance.logo.pixel(0, 0), Some(rgb_color(255.0, 0.0, 0.0).unwrap()));
        assert_eq!(appearance.logo.pixel(1, 1), Some(Color::Indexed(42)));
        assert_eq!(appearance.logo.pixel(1, 0), None);
        assert_eq!(appearance.wordmark.text, "Hi");
        assert_eq!(appearance.wordmark.colors.len(), 2);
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
    fn missing_and_empty_files_are_defaults_and_invalid_files_report_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("appearance.json");
        assert_eq!(load_from_path(&path).unwrap(), Appearance::default());
        std::fs::write(&path, "  \n").unwrap();
        assert_eq!(load_from_path(&path).unwrap(), Appearance::default());
        std::fs::write(&path, "\u{feff}").unwrap();
        assert_eq!(load_from_path(&path).unwrap(), Appearance::default());
        std::fs::write(&path, "\u{feff}{\"logo\":{\"pixels\":[\"a\"],\"colors\":{\"a\":\"#ff0000\"}}}").unwrap();
        assert_eq!(load_from_path(&path).unwrap().logo.pixels, ["a"]);
        std::fs::write(&path, r#"{"logo":{"pixels":["x"]}}"#).unwrap();
        let error = load_from_path(&path).unwrap_err();
        assert_eq!(error.path, path);
        assert!(error.diagnostic().contains("Invalid appearance file"));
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
        assert!(!error.message.is_empty());
        assert!(!current().header.show_version, "an invalid reload keeps the last good appearance");
        std::fs::remove_file(dir.path().join("appearance.json")).unwrap();
        init(dir.path()).unwrap();
        assert_eq!(current().as_ref(), &Appearance::default(), "a missing file resets to the defaults");
    }
}
