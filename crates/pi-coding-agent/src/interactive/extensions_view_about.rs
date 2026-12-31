//! Who made a marketplace extension, what it was ported from, and where its code and website are.

use super::component::{AboutField, Parity};
use crate::packages::MarketplaceEntry;
use crate::packages::marketplace::{MarketplaceAuthor, MarketplaceOrigin};

/// The details of `entry` that the index has. The author of a port is the author of the original.
pub(super) fn about_fields(entry: &MarketplaceEntry) -> Vec<AboutField> {
    let mut fields = Vec::new();
    if entry.ported_from.is_empty() {
        fields.extend(entry.author.as_ref().map(|author| author_field("Author", author)));
    } else {
        for origin in &entry.ported_from {
            let field = author_field("Author", &origin.author);
            if !fields.contains(&field) {
                fields.push(field);
            }
        }
        let is_original_author =
            |author: &&MarketplaceAuthor| entry.ported_from.iter().any(|origin| is_same_person(&origin.author, author));
        let porter = entry.author.as_ref().filter(|author| !is_original_author(author));
        fields.extend(porter.map(|author| author_field("Ported by", author)));
        fields.extend(entry.ported_from.iter().map(|origin| port_field(entry, origin)));
    }
    fields.extend(entry.inspired_by.iter().map(inspiration_field));
    fields.extend(repository_field(entry));
    fields.extend(entry.website.as_ref().map(|website| field("Website", website.clone(), Some(website.clone()))));
    fields
}

fn field(label: &'static str, text: String, url: Option<String>) -> AboutField {
    AboutField { label, text, url, parity: None }
}

fn is_same_person(a: &MarketplaceAuthor, b: &MarketplaceAuthor) -> bool {
    match (&a.handle, &b.handle) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => a.name == b.name,
    }
}

/// `Ada Lovelace (@ada)`, or `@ada` when the name repeats the handle.
fn author_text(author: &MarketplaceAuthor) -> String {
    match &author.handle {
        Some(handle) if author.name.eq_ignore_ascii_case(handle) => format!("@{handle}"),
        Some(handle) => format!("{} (@{handle})", author.name),
        None => author.name.clone(),
    }
}

fn author_field(label: &'static str, author: &MarketplaceAuthor) -> AboutField {
    let profile = author.handle.as_ref().map(|handle| format!("https://github.com/{handle}"));
    field(label, author_text(author), profile)
}

/// Parity is full only for a release that the index lists as verified.
fn port_field(entry: &MarketplaceEntry, origin: &MarketplaceOrigin) -> AboutField {
    let url = Some(origin.url.clone());
    let Some(version) = &origin.version else { return field("Ported from", origin.package.clone(), url) };
    let is_verified = entry.npm_parity.contains(&format!("{}@{version}", origin.package));
    AboutField {
        parity: Some(if is_verified { Parity::Full } else { Parity::Partial }),
        ..field("Ported from", format!("{} {version}", origin.package), url)
    }
}

fn inspiration_field(origin: &MarketplaceOrigin) -> AboutField {
    let text = format!("{} by {}", origin.package, author_text(&origin.author));
    field("Inspired by", text, Some(origin.url.clone()))
}

/// An external extension shows the repository and the commit. An older index has no `source_url`.
fn repository_field(entry: &MarketplaceEntry) -> Option<AboutField> {
    let pinned = entry.source.as_ref();
    let url = entry.source_url.as_ref().or(pinned.map(|source| &source.repository))?;
    let text = pinned.map_or_else(|| url.clone(), ToString::to_string);
    Some(field("Repository", text, Some(url.clone())))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn lines(extra: Value) -> Vec<String> {
        let mut entry = json!({
            "name": "goal", "version": "1.0.0", "binary": "pi-rust-ext",
            "author": { "name": "Ryan Yannelli", "handle": "yannelli" },
        });
        entry.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let line = |field: AboutField| {
            let parity = field.parity.map(|parity| format!(" {parity:?}")).unwrap_or_default();
            format!("{}: {}{parity}", field.label, field.text)
        };
        about_fields(&serde_json::from_value(entry).unwrap()).into_iter().map(line).collect()
    }

    fn origin(package: &str, version: Option<&str>, name: &str, handle: &str) -> Value {
        let url = format!("https://www.npmjs.com/package/{package}");
        json!({ "package": package, "version": version, "author": { "name": name, "handle": handle }, "url": url })
    }

    #[test]
    fn a_port_credits_the_original_author_and_the_porter() {
        let goal = origin("pi-goal-x", Some("0.34.1"), "Ada Lovelace", "ada");
        let expected = |parity: &str| {
            [
                "Author: Ada Lovelace (@ada)".to_string(),
                "Ported by: Ryan Yannelli (@yannelli)".to_string(),
                format!("Ported from: pi-goal-x 0.34.1 {parity}"),
            ]
        };
        assert_eq!(lines(json!({ "portedFrom": [goal] })), expected("Partial"));
        let other_version = json!({ "portedFrom": [goal], "npmParity": ["pi-goal-x@0.34.0"] });
        assert_eq!(lines(other_version), expected("Partial"));
        let verified = json!({ "portedFrom": [goal], "npmParity": ["pi-goal-x@0.34.1"] });
        assert_eq!(lines(verified), expected("Full"));
    }

    #[test]
    fn a_port_without_a_version_claims_no_parity() {
        let from = [origin("a-router", None, "Ada Lovelace", "ada"), origin("b-router", None, "grace", "Grace")];
        assert_eq!(
            lines(json!({ "portedFrom": from })),
            [
                "Author: Ada Lovelace (@ada)",
                "Author: @Grace",
                "Ported by: Ryan Yannelli (@yannelli)",
                "Ported from: a-router",
                "Ported from: b-router",
            ]
        );
    }

    #[test]
    fn the_author_of_the_original_is_no_porter() {
        let own = origin("pi-telnyx", Some("0.2.1"), "Ryan", "Yannelli");
        assert_eq!(
            lines(json!({ "portedFrom": [own] })),
            ["Author: Ryan (@Yannelli)", "Ported from: pi-telnyx 0.2.1 Partial"]
        );
    }

    #[test]
    fn an_inspired_extension_keeps_its_author_and_has_no_porter() {
        let chrome = origin("pi-chrome", None, "Ada Lovelace", "ada");
        assert_eq!(
            lines(json!({ "inspiredBy": [chrome] })),
            ["Author: Ryan Yannelli (@yannelli)", "Inspired by: pi-chrome by Ada Lovelace (@ada)"]
        );
    }
}
