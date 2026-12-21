//! How code mode names tools (upstream `names.ts`): the identifiers scripts use, and how the names scripts write
//! match tool names.

pub use crate::identifier::to_codemode_identifier;

/// A name as code mode compares the names scripts write: lowercase, without punctuation. `Delete-File`,
/// `delete_file` and `deleteFile` compare equal. The sandbox's prelude compares members the same way.
pub fn comparable_name(name: &str) -> String {
    name.to_lowercase().chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).collect()
}

/// The tool `name` names among `names`: the one of that exact name, else the only one equal to it as a
/// [`comparable_name`].
pub fn find_tool_named<'a, T>(tools: &'a [T], name: &str, name_of: impl Fn(&T) -> &str) -> Option<&'a T> {
    if let Some(exact) = tools.iter().find(|tool| name_of(tool) == name) {
        return Some(exact);
    }
    let wanted = comparable_name(name);
    let mut close = tools.iter().filter(|tool| comparable_name(name_of(tool)) == wanted);
    match (close.next(), close.next()) {
        (Some(only), None) => Some(only),
        _ => None,
    }
}

/// The pending namespace a call's name is under: the longest of `namespaces` that `name` starts with, followed by
/// `__`. The sandbox calls a pending namespace's tool by that namespace's name and the rest as the script wrote it.
pub fn pending_namespace_of<'a>(name: &str, namespaces: &'a [String]) -> Option<&'a str> {
    let mut found: Option<&str> = None;
    for namespace in namespaces {
        let under = name.strip_prefix(namespace.as_str()).is_some_and(|rest| rest.starts_with("__"));
        if under && found.is_none_or(|found| namespace.len() > found.len()) {
            found = Some(namespace);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_names_without_case_and_punctuation() {
        assert_eq!(comparable_name("Delete-File"), "deletefile");
        assert_eq!(comparable_name("deleteFile"), comparable_name("delete_file"));
        let tools = ["bash", "web_search", "webSearch2", "Read", "read"];
        let find = |name: &str| find_tool_named(&tools, name, |tool| tool).copied();
        assert_eq!(find("Bash"), Some("bash"));
        assert_eq!(find("webSearch"), Some("web_search"));
        // Two tools compare equal to `READ`, so it names neither; the exact name still wins.
        assert_eq!(find("READ"), None);
        assert_eq!(find("Read"), Some("Read"));
        assert_eq!(find("grep"), None);
    }

    #[test]
    fn finds_the_longest_pending_namespace() {
        let namespaces = ["mcp".to_string(), "mcp__docs".to_string(), "mcp__doc".to_string()];
        assert_eq!(pending_namespace_of("mcp__docs__search", &namespaces), Some("mcp__docs"));
        assert_eq!(pending_namespace_of("mcp__other__x", &namespaces), Some("mcp"));
        assert_eq!(pending_namespace_of("mcp__docs", &namespaces), Some("mcp"));
        assert_eq!(pending_namespace_of("docs__x", &namespaces), None);
        assert_eq!(pending_namespace_of("mcpx__y", &namespaces), None);
    }
}
