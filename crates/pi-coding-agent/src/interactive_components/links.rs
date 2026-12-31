//! Terminal hyperlinks to web pages.

use pi_tui::terminal_image::hyperlink;

/// The normalized `http:` or `https:` URL `value` names. The shared launcher also opens files
/// and custom protocols, so callers only open web URLs. Normalizing percent-encodes control
/// characters, which would otherwise end a terminal hyperlink early.
pub(crate) fn web_url(value: &str) -> Option<String> {
    let url = url::Url::parse(value).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.to_string())
}

/// `text` as a terminal hyperlink to `url` when that is a web URL, else plain `text`.
pub(crate) fn web_link(text: &str, url: &str) -> String {
    web_url(url).map_or_else(|| text.to_string(), |target| hyperlink(text, &target))
}
