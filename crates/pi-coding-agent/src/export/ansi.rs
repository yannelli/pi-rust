//! ANSI SGR text to HTML with inline styles (upstream `ansi-to-html.ts`): 16 colors,
//! the 256-color palette, true color, bold, dim, italic, underline, resets, and OSC 8 hyperlinks.
//! Other escape sequences are dropped.

const ANSI_COLORS: [&str; 16] = [
    "#000000", "#800000", "#008000", "#808000", "#000080", "#800080", "#008080", "#c0c0c0", "#808080", "#ff0000",
    "#00ff00", "#ffff00", "#0000ff", "#ff00ff", "#00ffff", "#ffffff",
];

fn color_256_to_hex(index: i64) -> String {
    if index < 16 {
        // JavaScript indexes past the table (negative values) as `undefined`.
        return usize::try_from(index).ok().and_then(|i| ANSI_COLORS.get(i)).map_or("undefined", |c| c).to_string();
    }
    if index < 232 {
        let cube = index - 16;
        let component = |n: i64| if n == 0 { 0 } else { 55 + n * 40 };
        return format!("#{:02x}{:02x}{:02x}", component(cube / 36), component(cube % 36 / 6), component(cube % 6));
    }
    let gray = 8 + (index - 232) * 10;
    format!("#{gray:02x}{gray:02x}{gray:02x}")
}

/// Escape `& < > " '` for HTML text and attributes.
pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#039;"),
            _ => out.push(c),
        }
    }
    out
}

#[derive(Default)]
struct TextStyle {
    fg: Option<String>,
    bg: Option<String>,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
}

impl TextStyle {
    fn css(&self) -> String {
        let mut parts = Vec::new();
        if let Some(fg) = &self.fg {
            parts.push(format!("color:{fg}"));
        }
        if let Some(bg) = &self.bg {
            parts.push(format!("background-color:{bg}"));
        }
        for (on, css) in [
            (self.bold, "font-weight:bold"),
            (self.dim, "opacity:0.6"),
            (self.italic, "font-style:italic"),
            (self.underline, "text-decoration:underline"),
        ] {
            if on {
                parts.push(css.to_string());
            }
        }
        parts.join(";")
    }

    fn is_styled(&self) -> bool {
        self.fg.is_some() || self.bg.is_some() || self.bold || self.dim || self.italic || self.underline
    }

    /// Extended color after `38`/`48`: returns the color and how many params it used.
    fn extended(params: &[i64], i: usize) -> Option<(String, usize)> {
        match params.get(i + 1) {
            Some(5) if params.len() > i + 2 => Some((color_256_to_hex(params[i + 2]), 2)),
            Some(2) if params.len() > i + 4 => {
                Some((format!("rgb({},{},{})", params[i + 2], params[i + 3], params[i + 4]), 4))
            }
            _ => None,
        }
    }

    fn apply(&mut self, params: &[i64]) {
        let mut i = 0;
        while i < params.len() {
            match params[i] {
                0 => *self = Self::default(),
                1 => self.bold = true,
                2 => self.dim = true,
                3 => self.italic = true,
                4 => self.underline = true,
                22 => (self.bold, self.dim) = (false, false),
                23 => self.italic = false,
                24 => self.underline = false,
                code @ 30..=37 => self.fg = Some(ANSI_COLORS[(code - 30) as usize].into()),
                38 => {
                    if let Some((color, used)) = Self::extended(params, i) {
                        self.fg = Some(color);
                        i += used;
                    }
                }
                39 => self.fg = None,
                code @ 40..=47 => self.bg = Some(ANSI_COLORS[(code - 40) as usize].into()),
                48 => {
                    if let Some((color, used)) = Self::extended(params, i) {
                        self.bg = Some(color);
                        i += used;
                    }
                }
                49 => self.bg = None,
                code @ 90..=97 => self.fg = Some(ANSI_COLORS[(code - 90 + 8) as usize].into()),
                code @ 100..=107 => self.bg = Some(ANSI_COLORS[(code - 100 + 8) as usize].into()),
                _ => {}
            }
            i += 1;
        }
    }
}

/// JavaScript `parseInt(p, 10) || 0` for a run of ASCII digits.
fn parse_param(param: &str) -> i64 {
    if param.is_empty() {
        return 0;
    }
    param.parse::<f64>().map_or(0, |v| if v > i64::MAX as f64 { i64::MAX } else { v as i64 })
}

/// An escape sequence of rendered tool output.
enum Escape<'a> {
    /// `ESC [ digits-and-semicolons m` with its parameters.
    Sgr(&'a str),
    /// `ESC ] payload` up to BEL or ST.
    Osc(&'a str),
    /// Other CSI sequences and APC sequences, which HTML has no use for.
    Other,
}

/// The payload of an OSC or APC sequence that starts at `from`, and the offset after its BEL or ST.
fn string_sequence(text: &str, from: usize) -> Option<(&str, usize)> {
    let end = from + text[from..].find(['\x07', '\x1b'])?;
    match &text.as_bytes()[end..] {
        [b'\x07', ..] => Some((&text[from..end], end + 1)),
        [_, b'\\', ..] => Some((&text[from..end], end + 2)),
        _ => None,
    }
}

/// The sequence that starts at the ESC at `esc`, and the offset after it.
fn escape_at(text: &str, esc: usize) -> Option<(Escape<'_>, usize)> {
    let bytes = text.as_bytes();
    let start = esc + 2;
    match bytes.get(esc + 1)? {
        b'[' => {
            let run =
                |from: usize, accept: fn(&u8) -> bool| from + bytes[from..].iter().take_while(|b| accept(b)).count();
            let params = run(start, |b| b.is_ascii_digit() || *b == b';');
            if bytes.get(params) == Some(&b'm') {
                return Some((Escape::Sgr(&text[start..params]), params + 1));
            }
            let end = run(run(start, |b| matches!(b, b'0'..=b'?')), |b| matches!(b, b' '..=b'/'));
            bytes.get(end).is_some_and(|b| matches!(b, b'@'..=b'~')).then_some((Escape::Other, end + 1))
        }
        b']' => string_sequence(text, start).map(|(payload, end)| (Escape::Osc(payload), end)),
        b'_' => string_sequence(text, start).map(|(_, end)| (Escape::Other, end)),
        _ => None,
    }
}

/// `text` as runs of plain text and the escape sequence after each. An ESC that starts no sequence
/// is dropped.
fn split_escapes(text: &str) -> impl Iterator<Item = (&str, Option<Escape<'_>>)> {
    let mut rest = Some(0);
    std::iter::from_fn(move || {
        let from = rest?;
        let Some(esc) = text[from..].find('\x1b').map(|offset| from + offset) else {
            rest = None;
            return Some((&text[from..], None));
        };
        let (escape, end) = escape_at(text, esc).map_or((None, esc + 1), |(escape, end)| (Some(escape), end));
        rest = Some(end);
        Some((&text[from..esc], escape))
    })
}

/// `text` without the escape sequences [`ansi_to_html`] converts or drops.
pub(super) fn strip_ansi_escapes(text: &str) -> String {
    split_escapes(text).map(|(plain, _)| plain).collect()
}

/// The target of an OSC 8 payload (`8;params;url`): `Some(None)` closes the link. Only web and mail
/// links stay links.
fn hyperlink_target(payload: &str) -> Option<Option<String>> {
    let (_, url) = payload.strip_prefix("8;")?.split_once(';')?;
    // Browsers strip C0 controls from URLs, so they go before the scheme check.
    let url: String = url.trim().chars().filter(|c| !c.is_ascii_control()).collect();
    let scheme = url.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase());
    Some(matches!(scheme.as_deref(), Some("http" | "https" | "mailto")).then_some(url))
}

/// Convert ANSI-styled text to HTML with inline `<span style>` runs and `<a href>` links.
pub fn ansi_to_html(text: &str) -> String {
    let mut style = TextStyle::default();
    let mut result = String::new();
    let mut in_span = false;
    let mut in_link = false;
    for (plain, escape) in split_escapes(text) {
        result.push_str(&escape_html(plain));
        let link = match escape {
            None | Some(Escape::Other) => continue,
            Some(Escape::Sgr("")) => {
                style.apply(&[0]);
                None
            }
            Some(Escape::Sgr(params)) => {
                style.apply(&params.split(';').map(parse_param).collect::<Vec<_>>());
                None
            }
            Some(Escape::Osc(payload)) => match hyperlink_target(payload) {
                Some(target) => Some(target),
                None => continue,
            },
        };
        if std::mem::take(&mut in_span) {
            result.push_str("</span>");
        }
        // Spans nest inside the link, so the style reopens after a link change.
        if let Some(target) = link {
            if std::mem::take(&mut in_link) {
                result.push_str("</a>");
            }
            if let Some(url) = target {
                result.push_str(&format!("<a href=\"{}\">", escape_html(&url)));
                in_link = true;
            }
        }
        if style.is_styled() {
            result.push_str(&format!("<span style=\"{}\">", style.css()));
            in_span = true;
        }
    }
    if in_span {
        result.push_str("</span>");
    }
    if in_link {
        result.push_str("</a>");
    }
    result
}

/// Each line becomes `<div class="ansi-line">`, with `&nbsp;` for empty lines.
pub fn ansi_lines_to_html<S: AsRef<str>>(lines: &[S]) -> String {
    lines
        .iter()
        .map(|line| {
            let html = ansi_to_html(line.as_ref());
            format!("<div class=\"ansi-line\">{}</div>", if html.is_empty() { "&nbsp;" } else { &html })
        })
        .collect()
}
