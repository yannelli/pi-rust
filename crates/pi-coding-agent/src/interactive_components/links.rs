//! Terminal hyperlinks to web pages.

use pi_tui::terminal_image::hyperlink;

/// The normalized `http:` or `https:` URL `value` names. The shared launcher also opens files
/// and custom protocols, so callers only open web URLs. Normalizing percent-encodes control
/// characters, which would otherwise end a terminal hyperlink early.
pub(crate) fn web_url(value: &str) -> Option<String> {
    if !has_explicit_authority(value) {
        return None;
    }
    let url = url::Url::parse(value).ok()?;
    let is_dots = matches!(url.host(), Some(url::Host::Domain(domain)) if domain.trim_matches('.').is_empty());
    (matches!(url.scheme(), "http" | "https") && !is_dots).then(|| url.to_string())
}

/// The parser accepts `https:docs` and `https:///docs` as `https://docs/`, so check the text itself.
fn has_explicit_authority(value: &str) -> bool {
    let Some((scheme, rest)) = value.split_once("://") else { return false };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or_default();
    // The parser drops tabs and line breaks anywhere in a URL.
    authority.chars().any(|c| !matches!(c, '\t' | '\n' | '\r'))
}

/// `text` as a terminal hyperlink to `url` when that is a web URL, else plain `text`.
pub(crate) fn web_link(text: &str, url: &str) -> String {
    web_url(url).map_or_else(|| text.to_string(), |target| hyperlink(text, &target))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_urls_need_a_host_in_the_text() {
        for malformed in [
            "https:///docs",
            "https:docs",
            "https:/docs",
            "https://\n/docs",
            "https://./",
            "https://../docs",
            "https://%2e/",
            "https://",
            " https://example.com",
            "file:///etc/passwd",
            "ftp://example.com",
        ] {
            assert_eq!(web_url(malformed), None, "{malformed:?}");
        }
    }

    #[test]
    fn web_urls_keep_local_and_ipv6_hosts() {
        for (value, normalized) in [
            ("https://example.com", "https://example.com/"),
            ("HTTPS://Example.com/a b", "https://example.com/a%20b"),
            ("http://localhost:1455/auth/callback?code=1", "http://localhost:1455/auth/callback?code=1"),
            ("http://127.0.0.1:8080/", "http://127.0.0.1:8080/"),
            ("http://[::1]:8080/callback", "http://[::1]:8080/callback"),
            ("https://user@example.com./", "https://user@example.com./"),
        ] {
            assert_eq!(web_url(value).as_deref(), Some(normalized), "{value:?}");
        }
    }
}
