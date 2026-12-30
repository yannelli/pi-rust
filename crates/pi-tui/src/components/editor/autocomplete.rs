//! Editor side of autocomplete: when to ask the provider, debouncing, stale results, and applying
//! a completion.

use std::rc::{Rc, Weak};
use std::time::Duration;

use super::Shared;
use super::popup::{AutocompleteList, SLASH_COMMAND_COLUMN_BOUNDS};
use super::state::{AutocompleteMode, DEFAULT_TRIGGER_CHARACTERS, EditorCore};
use super::task::{Latch, spawn_local};
use crate::autocomplete::{
    AbortController, AutocompleteItem, AutocompleteProvider, AutocompleteSuggestions, SuggestionOptions,
    is_autocomplete_separator,
};
use crate::ui_loop;
use crate::utils::{is_js_whitespace, is_whitespace_char};

/// Debounce for symbol completions (`@`, `#`, provider triggers) while typing.
const SYMBOL_DEBOUNCE: Duration = Duration::from_millis(20);

/// How long an aborted request can hold up the next one.
const ABORT_GRACE: Duration = Duration::from_millis(250);

/// Wrappers that may open a token in prose, like `(@src` or `` `@src ``.
const TOKEN_WRAPPERS: [char; 5] = ['(', '[', '{', '<', '`'];

#[derive(Clone, Copy, Debug)]
pub(super) struct RequestOptions {
    pub force: bool,
    pub explicit_tab: bool,
}

fn trim_start(text: &str) -> &str {
    text.trim_start_matches(is_js_whitespace)
}

/// True when `text` ends inside a trigger token: a boundary, optional wrappers, then `@"...` or a
/// trigger character followed by non-separators (upstream `buildTriggerPattern`).
pub(super) fn matches_trigger_context(text: &str, triggers: &[String]) -> bool {
    // A quoted attachment may contain separators: `@"my folder/`.
    if let Some(quote) = text.rfind('"')
        && text[..quote].ends_with('@')
    {
        let before_wrappers = text[..quote - 1].trim_end_matches(TOKEN_WRAPPERS);
        if before_wrappers.chars().next_back().is_none_or(is_autocomplete_separator) {
            return true;
        }
    }

    let token_start = text.char_indices().rfind(|(_, c)| is_autocomplete_separator(*c));
    let token = token_start.map_or(text, |(index, c)| &text[index + c.len_utf8()..]);
    for c in token.chars() {
        if triggers.iter().any(|trigger| trigger.chars().eq(std::iter::once(c))) {
            return true;
        }
        if !TOKEN_WRAPPERS.contains(&c) {
            break;
        }
    }
    false
}

impl EditorCore {
    /// A list that is open or loading is asked of the new provider and stays open meanwhile. Closing it, as upstream
    /// does, leaves the typed command without suggestions: nothing asks again before the next key.
    pub fn set_autocomplete_provider(&mut self, provider: Rc<dyn AutocompleteProvider>) {
        let open = self.autocomplete_mode.map(|mode| mode == AutocompleteMode::Force);
        let request = self.autocomplete_request.or(open.map(|force| RequestOptions { force, explicit_tab: false }));
        let unmatched = self.autocomplete_unmatched;
        self.cancel_autocomplete_request();
        let mut triggers: Vec<String> = DEFAULT_TRIGGER_CHARACTERS.iter().map(|c| c.to_string()).collect();
        for trigger in provider.trigger_characters() {
            let single = trigger.encode_utf16().count() == 1;
            if single && trigger != "/" && !is_whitespace_char(&trigger) && !triggers.contains(&trigger) {
                triggers.push(trigger);
            }
        }
        self.trigger_characters = triggers;
        self.provider = Some(provider);
        if let Some(options) = request {
            self.request_autocomplete(options);
        } else if unmatched {
            // The typed text had no matches, such as `/login ` before the providers loaded.
            self.request_autocomplete_in_context();
        }
    }

    pub fn matches_trigger_context(&self, text: &str) -> bool {
        matches_trigger_context(text, &self.trigger_characters)
    }

    /// The slash menu only opens on the first line.
    pub fn is_in_slash_command_context(&self, text_before_cursor: &str) -> bool {
        self.state.cursor_line == 0 && trim_start(text_before_cursor).starts_with('/')
    }

    /// A slash command name is being typed: "/mo", not "/model cla" or "/open /tm".
    pub(super) fn is_in_slash_command_name_context(&self, text_before_cursor: &str) -> bool {
        self.is_in_slash_command_context(text_before_cursor) && !trim_start(text_before_cursor).contains(' ')
    }

    /// An argument of a slash command starts at the cursor: "/model " or "/mcp login ".
    fn is_at_slash_argument_start(&self) -> bool {
        let before = self.text_before_cursor();
        self.is_in_slash_command_context(before) && before.ends_with(is_js_whitespace)
    }

    pub fn try_trigger_autocomplete(&mut self) {
        self.request_autocomplete(RequestOptions { force: false, explicit_tab: false });
    }

    /// Tab without an open popup: complete a command name, otherwise force path completion.
    pub fn handle_tab_completion(&mut self) {
        if self.provider.is_none() {
            return;
        }
        let in_command_name = self.is_in_slash_command_name_context(self.text_before_cursor());
        self.request_autocomplete(RequestOptions { force: !in_command_name, explicit_tab: true });
    }

    pub fn update_autocomplete(&mut self) {
        let Some(mode) = self.autocomplete_mode else { return };
        if self.provider.is_none() {
            return;
        }
        self.request_autocomplete(RequestOptions { force: mode == AutocompleteMode::Force, explicit_tab: false });
    }

    /// After an edit, an open list follows the text, and a closed one may have matches again.
    pub fn refresh_autocomplete(&mut self) {
        match self.autocomplete_mode {
            // Completing files of an empty text would list the whole folder.
            Some(AutocompleteMode::Force) if self.text_before_cursor().is_empty() => self.cancel_autocomplete(),
            Some(_) => self.update_autocomplete(),
            None => self.request_autocomplete_in_context(),
        }
    }

    /// Requests completions when the cursor is in a slash command or a trigger token.
    fn request_autocomplete_in_context(&mut self) {
        let before = self.text_before_cursor();
        if self.is_in_slash_command_context(before) || self.matches_trigger_context(before) {
            self.try_trigger_autocomplete();
        }
    }

    fn request_autocomplete(&mut self, options: RequestOptions) {
        let Some(provider) = self.provider.clone() else { return };
        if options.force
            && !provider.should_trigger_file_completion(
                &self.state.lines,
                self.state.cursor_line,
                self.state.cursor_col,
            )
        {
            return;
        }
        self.cancel_autocomplete_request();
        self.autocomplete_start_token += 1;
        let token = self.autocomplete_start_token;
        self.autocomplete_request = Some(options);

        let debounce =
            !options.explicit_tab && !options.force && self.matches_trigger_context(self.text_before_cursor());
        if debounce {
            let weak = self.self_ref.clone();
            self.autocomplete_debounce = Some(ui_loop::set_timeout(SYMBOL_DEBOUNCE, move || {
                let Some(shared) = weak.upgrade() else { return };
                let Ok(mut core) = shared.core.try_borrow_mut() else { return };
                core.autocomplete_debounce = None;
                core.start_autocomplete_request(token, options);
            }));
            return;
        }
        self.start_autocomplete_request(token, options);
    }

    /// Queues a request behind the one still running, like upstream's chained request task.
    fn start_autocomplete_request(&mut self, token: u64, options: RequestOptions) {
        let running = self.autocomplete_latch.take();
        let latch = Latch::default();
        self.autocomplete_latch = Some(latch.clone());
        let weak = self.self_ref.clone();
        spawn_local(async move {
            if let Some(running) = running {
                running.wait().await;
            }
            run_request(weak, token, options).await;
            latch.set();
        });
    }

    fn finish_request(
        &mut self,
        request_id: u64,
        controller: &AbortController,
        snapshot: &(String, usize, usize),
        suggestions: Option<AutocompleteSuggestions>,
        options: RequestOptions,
    ) {
        if controller.signal().is_aborted() || request_id != self.autocomplete_request_id {
            return;
        }
        // The latest request ended, so nothing loads anymore even when its answer no longer fits the text.
        self.autocomplete_request = None;
        self.autocomplete_abort = None;
        if self.get_text() != snapshot.0 || self.state.cursor_line != snapshot.1 || self.state.cursor_col != snapshot.2
        {
            return;
        }
        let Some(suggestions) = suggestions.filter(|s| !s.items.is_empty()) else {
            self.cancel_autocomplete();
            self.autocomplete_unmatched = !options.force;
            self.request_render();
            return;
        };
        if options.force && options.explicit_tab && suggestions.items.len() == 1 {
            self.apply_completion_item(&suggestions.items[0], &suggestions.prefix);
            self.request_next_arguments();
            self.request_render();
            return;
        }
        let mode = if options.force { AutocompleteMode::Force } else { AutocompleteMode::Regular };
        self.show_suggestions(suggestions, mode);
        self.request_render();
    }

    fn show_suggestions(&mut self, suggestions: AutocompleteSuggestions, mode: AutocompleteMode) {
        let bounds = suggestions.prefix.starts_with('/').then_some(SLASH_COMMAND_COLUMN_BOUNDS);
        // The same text asked again, of a new provider: keep the row the user moved to.
        let kept = self.autocomplete_list.as_ref().filter(|_| self.autocomplete_prefix == suggestions.prefix);
        let kept = kept.and_then(|list| list.selected_item()).map(|item| item.value.as_str());
        let kept = kept.and_then(|value| suggestions.items.iter().position(|item| item.value == value));
        // No row starts out chosen for an argument the user has not begun, so Enter still runs the command as typed.
        let selected = if mode == AutocompleteMode::Regular && self.is_at_slash_argument_start() {
            kept
        } else {
            kept.or_else(|| best_match_index(&suggestions.items, &suggestions.prefix)).or(Some(0))
        };
        let theme = self.theme.select_list.clone();
        let mut list = AutocompleteList::new(suggestions.items, self.autocomplete_max_visible, theme, bounds);
        list.set_selected_index(selected);
        self.autocomplete_prefix = suggestions.prefix;
        self.autocomplete_list = Some(list);
        self.autocomplete_mode = Some(mode);
    }

    /// Applies `item` for `prefix` as one undo step.
    pub fn apply_completion_item(&mut self, item: &AutocompleteItem, prefix: &str) {
        let Some(provider) = self.provider.clone() else { return };
        self.push_undo_snapshot();
        self.last_action = None;
        let result =
            provider.apply_completion(&self.state.lines, self.state.cursor_line, self.state.cursor_col, item, prefix);
        self.state.lines = if result.lines.is_empty() { vec![String::new()] } else { result.lines };
        self.state.cursor_line = result.cursor_line.min(self.state.lines.len() - 1);
        let mut col = result.cursor_col.min(self.current_line().len());
        while !self.current_line().is_char_boundary(col) {
            col -= 1;
        }
        self.set_cursor_col(col);
        self.emit_change();
    }

    /// Applies the selected popup item and closes the popup.
    pub fn accept_completion(&mut self, item: &AutocompleteItem) {
        if self.provider.is_none() {
            return;
        }
        let prefix = self.autocomplete_prefix.clone();
        self.apply_completion_item(item, &prefix);
        self.cancel_autocomplete();
        self.request_next_arguments();
    }

    /// Lists the arguments that can follow a completed command name or argument.
    fn request_next_arguments(&mut self) {
        if self.is_at_slash_argument_start() {
            self.try_trigger_autocomplete();
        }
    }

    pub fn cancel_autocomplete_request(&mut self) {
        self.autocomplete_start_token += 1;
        self.autocomplete_request = None;
        self.autocomplete_unmatched = false;
        if let Some(timer) = self.autocomplete_debounce.take() {
            ui_loop::clear_timer(timer);
        }
        if let Some(controller) = self.autocomplete_abort.take() {
            controller.abort();
            // The next request waits for this one, so one that never ends stopped completions for good.
            if let Some(latch) = self.autocomplete_latch.clone() {
                ui_loop::set_timeout(ABORT_GRACE, move || latch.set());
            }
        }
    }

    pub fn cancel_autocomplete(&mut self) {
        self.cancel_autocomplete_request();
        self.autocomplete_mode = None;
        self.autocomplete_list = None;
        self.autocomplete_prefix.clear();
    }
}

/// Exact value match first, then the first value starting with the prefix (case-sensitive).
fn best_match_index(items: &[AutocompleteItem], prefix: &str) -> Option<usize> {
    if prefix.is_empty() {
        return None;
    }
    items
        .iter()
        .position(|item| item.value == prefix)
        .or_else(|| items.iter().position(|item| item.value.starts_with(prefix)))
}

/// Calls the provider and applies its answer if the editor has not changed meanwhile.
async fn run_request(weak: Weak<Shared>, token: u64, options: RequestOptions) {
    let (controller, request_id, snapshot, pending) = {
        let Some(shared) = weak.upgrade() else { return };
        let Ok(mut core) = shared.core.try_borrow_mut() else { return };
        if token != core.autocomplete_start_token {
            return;
        }
        let Some(provider) = core.provider.clone() else { return };
        let controller = AbortController::new();
        core.autocomplete_abort = Some(controller.clone());
        core.autocomplete_request_id += 1;
        let snapshot = (core.get_text(), core.state.cursor_line, core.state.cursor_col);
        let pending = provider.get_suggestions(
            &core.state.lines,
            core.state.cursor_line,
            core.state.cursor_col,
            SuggestionOptions { signal: controller.signal(), force: options.force },
        );
        (controller, core.autocomplete_request_id, snapshot, pending)
    };
    let suggestions = pending.await;
    let Some(shared) = weak.upgrade() else { return };
    if let Ok(mut core) = shared.core.try_borrow_mut() {
        core.finish_request(request_id, &controller, &snapshot, suggestions, options);
    }
    shared.dispatch();
}
