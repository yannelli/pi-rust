//! Argument completions of built-in commands with a fixed set of arguments.

use pi_tui::AutocompleteItem;
use pi_tui::fuzzy::fuzzy_filter;

/// An argument and its description. A trailing space marks one that takes a value of its own.
type Choice = (&'static str, &'static str);

const FAST: &[Choice] = &[("on", ""), ("off", ""), ("status", "")];
const WIDGETS: &[Choice] = &[
    ("collapse", "Show one line for each widget"),
    ("expand", "Show all lines"),
    ("auto", "Collapse only when the widgets do not fit"),
    ("toggle", "Collapse or expand"),
];
const DIFF: &[Choice] = &[("--stat", "Leave out the diff")];
const ACP: &[Choice] = &[
    ("mode", "Change the mode and settings of the agent"),
    ("sessions", "Open a session of the agent"),
    ("delete", "Delete a session of the agent"),
    ("status", "Show the agent, sandbox, and MCP servers"),
    ("context", "Show the context use of the agent"),
    ("compact", "Compact the context of the agent"),
    ("login-mcp ", "Sign in to an MCP server of the agent"),
    ("auto-approve ", "Approve tool requests in this session"),
];
const ACP_AUTO_APPROVE: &[Choice] = &[("auto-approve on", ""), ("auto-approve off", ""), ("auto-approve status", "")];

/// The arguments of `/<command>` that match `prefix`; `None` when there are none.
pub(super) fn fixed_completions(command: &str, prefix: &str) -> Option<Vec<AutocompleteItem>> {
    let choices = match command {
        "fast" => FAST,
        "widgets" => WIDGETS,
        "diff" => DIFF,
        "acp" if prefix.starts_with("auto-approve ") => ACP_AUTO_APPROVE,
        "acp" => ACP,
        _ => return None,
    };
    let filtered = fuzzy_filter(choices.to_vec(), prefix, |(value, _): &Choice| *value);
    (!filtered.is_empty()).then(|| filtered.into_iter().map(choice_item).collect())
}

fn choice_item((value, description): Choice) -> AutocompleteItem {
    let item = AutocompleteItem::new(value, value.trim_end());
    if description.is_empty() { item } else { item.with_description(description) }
}

/// The providers that match `prefix`; `None` when there are none.
pub(super) fn provider_completions(providers: Vec<String>, prefix: &str) -> Option<Vec<AutocompleteItem>> {
    let filtered = fuzzy_filter(providers, prefix, |provider: &String| provider.as_str());
    (!filtered.is_empty())
        .then(|| filtered.into_iter().map(|provider| AutocompleteItem::new(provider.clone(), provider)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interactive::autocomplete::BUILTIN_SLASH_COMMANDS;

    fn values(command: &str, prefix: &str) -> Vec<String> {
        fixed_completions(command, prefix).unwrap_or_default().into_iter().map(|item| item.value).collect()
    }

    #[test]
    fn offers_the_matching_arguments() {
        assert_eq!(values("fast", "o"), ["on", "off"]);
        assert_eq!(values("widgets", "ex"), ["expand"]);
        assert_eq!(values("diff", "--"), ["--stat"]);
        assert_eq!(values("diff", "src/"), Vec::<String>::new());
        assert_eq!(values("acp", "se"), ["sessions"]);
        assert_eq!(values("acp", "auto"), ["auto-approve "]);
        assert_eq!(values("acp", "auto-approve "), ["auto-approve on", "auto-approve off", "auto-approve status"]);
        assert_eq!(values("acp", "auto-approve of"), ["auto-approve off"]);
        assert_eq!(values("model", ""), Vec::<String>::new());
        let providers = || vec!["anthropic".to_string(), "openai-codex".to_string()];
        assert_eq!(provider_completions(providers(), "cod").unwrap()[0].value, "openai-codex");
        assert_eq!(provider_completions(providers(), "zz"), None);
    }

    /// The hint lists every argument, so a new one in the hint also needs a completion.
    #[test]
    fn completes_every_argument_of_the_hints() {
        for command in ["fast", "widgets", "diff", "acp"] {
            let hint = BUILTIN_SLASH_COMMANDS.iter().find(|(name, _, _)| *name == command).and_then(|entry| entry.2);
            let words = hint.unwrap().split(['[', ']', '|', ' ']).filter(|word| !word.is_empty() && *word != "path");
            let mut offered = values(command, "");
            offered.extend(values(command, "auto-approve "));
            for word in words {
                let found = offered.iter().any(|value| value.split(' ').any(|part| part == word));
                assert!(found, "/{command} {word}");
            }
        }
    }
}
