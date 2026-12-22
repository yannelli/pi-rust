//! Claude's refusals of strict tools (upstream `api/strict-tool-rejections.ts`), shared by the Anthropic and
//! Bedrock providers, which run the same Claude checks.

use std::collections::{HashSet, VecDeque};
use std::sync::{LazyLock, Mutex, PoisonError};

/// The strict tools exceed Claude's limits.
pub const STRICT_TOOL_LIMITS_EXCEEDED: &str = "strict_tool_limits_exceeded";
/// A strict tool schema has a keyword that is not part of JSON Schema, which Claude 5.6 and later reject.
pub const STRICT_TOOL_SCHEMA_UNSUPPORTED: &str = "strict_tool_schema_unsupported";
/// The reply stopped because Claude could not produce output matching a strict schema.
pub const SCHEMA_ENFORCEMENT_FAILED: &str = "schema_enforcement_failed";

/// Claude rejects a request whose strict tools exceed its limits with one of these messages. Observed limits: 20
/// strict tools, and 16 optional or union-typed parameters across all strict tools.
const STRICT_TOOL_LIMIT_ERROR_MESSAGES: [&str; 3] = [
    "The compiled grammar is too large",
    "Too many strict tools (",
    "Schemas contains too many parameters with union types (",
];

// Claude 5.6 and later reject keywords outside JSON Schema in strict schemas, such as OpenAPI's `nullable`. Observed:
// "tools.create_ticket.input_schema: property 'x-order' at '#/properties/title' is not supported, because it is not
// a JSON Schema keyword. Remove it."
const STRICT_TOOL_SCHEMA_ERROR_MESSAGE: &str = "is not supported, because it is not a JSON Schema keyword";

/// Why a provider error message rejects the request's strict tools, or `None` for any other error.
pub fn strict_tool_rejection_reason(message: &str) -> Option<&'static str> {
    if STRICT_TOOL_LIMIT_ERROR_MESSAGES.iter().any(|limit| message.contains(limit)) {
        return Some(STRICT_TOOL_LIMITS_EXCEEDED);
    }
    message.contains(STRICT_TOOL_SCHEMA_ERROR_MESSAGE).then_some(STRICT_TOOL_SCHEMA_UNSUPPORTED)
}

const MAX_SESSIONS_WITH_REJECTED_STRICT_TOOLS: usize = 10_000;

/// Sessions in the order they were first marked, at most `limit` of them.
struct RejectedSessions {
    sessions: HashSet<String>,
    order: VecDeque<String>,
    limit: usize,
}

impl RejectedSessions {
    fn new(limit: usize) -> Self {
        Self { sessions: HashSet::new(), order: VecDeque::new(), limit }
    }

    fn mark(&mut self, session_id: &str) {
        if !self.sessions.insert(session_id.to_string()) {
            return;
        }
        self.order.push_back(session_id.to_string());
        if self.order.len() > self.limit
            && let Some(oldest) = self.order.pop_front()
        {
            self.sessions.remove(&oldest);
        }
    }

    fn contains(&self, session_id: &str) -> bool {
        self.sessions.contains(session_id)
    }

    /// Forget one session, or every session without one.
    fn forget(&mut self, session_id: Option<&str>) {
        match session_id {
            Some(session_id) => {
                if self.sessions.remove(session_id) {
                    self.order.retain(|marked| marked != session_id);
                }
            }
            None => {
                self.sessions.clear();
                self.order.clear();
            }
        }
    }
}

/// Sessions whose strict tools Claude rejected or could not follow. Their later requests send `strict: "prefer"`
/// tools non-strict right away: the tool set rarely changes between turns, so trying strict again would only repeat
/// the failure, and switching back to strict later would rewrite the tool definitions and miss the prompt cache.
static REJECTED: LazyLock<Mutex<RejectedSessions>> =
    LazyLock::new(|| Mutex::new(RejectedSessions::new(MAX_SESSIONS_WITH_REJECTED_STRICT_TOOLS)));

fn rejected() -> std::sync::MutexGuard<'static, RejectedSessions> {
    REJECTED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Record that Claude rejected a session's strict tools; does nothing without a session. Entries are freed by
/// [`crate::session_resources::cleanup_session_resources`] when a session ends; the cap of 10,000 sessions bounds
/// memory for callers that never call it, and a dropped session just pays one more rejection.
pub fn mark_strict_tools_rejected(session_id: Option<&str>) {
    if let Some(session_id) = session_id {
        rejected().mark(session_id);
    }
}

/// Whether Claude rejected the strict tools of an earlier request of this session.
pub fn have_strict_tools_been_rejected(session_id: Option<&str>) -> bool {
    session_id.is_some_and(|session_id| rejected().contains(session_id))
}

pub(crate) fn forget_strict_tool_rejections(session_id: Option<&str>) {
    rejected().forget(session_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_rejection_messages() {
        let cases = [
            (
                "The compiled grammar is too large, which would cause performance issues.",
                Some(STRICT_TOOL_LIMITS_EXCEEDED),
            ),
            (
                "Too many strict tools (32). The maximum number of strict tools supported is 20.",
                Some(STRICT_TOOL_LIMITS_EXCEEDED),
            ),
            (
                "Schemas contains too many parameters with union types (480 parameters with type arrays or anyOf).",
                Some(STRICT_TOOL_LIMITS_EXCEEDED),
            ),
            (
                "tools.create_ticket.input_schema: property 'x-order' at '#/properties/title' is not supported, because it is not a JSON Schema keyword. Remove it.",
                Some(STRICT_TOOL_SCHEMA_UNSUPPORTED),
            ),
            ("Invalid tool schema", None),
            ("Too many strict tools", None),
        ];
        for (message, reason) in cases {
            assert_eq!(strict_tool_rejection_reason(message), reason, "{message}");
        }
    }

    #[test]
    fn remembers_marked_sessions_until_their_cleanup() {
        let mut sessions = RejectedSessions::new(MAX_SESSIONS_WITH_REJECTED_STRICT_TOOLS);
        sessions.mark("a");
        sessions.mark("b");
        sessions.mark("a");
        assert!(sessions.contains("a") && sessions.contains("b") && !sessions.contains("c"));
        sessions.forget(Some("a"));
        assert!(!sessions.contains("a") && sessions.contains("b"));
        sessions.forget(None);
        assert!(!sessions.contains("b"));

        mark_strict_tools_rejected(None);
        assert!(!have_strict_tools_been_rejected(None));
        mark_strict_tools_rejected(Some("strict-rejections-global"));
        assert!(have_strict_tools_been_rejected(Some("strict-rejections-global")));
        crate::session_resources::cleanup_session_resources(Some("strict-rejections-global"));
        assert!(!have_strict_tools_been_rejected(Some("strict-rejections-global")));
    }

    #[test]
    fn drops_the_oldest_session_beyond_the_limit() {
        let mut sessions = RejectedSessions::new(MAX_SESSIONS_WITH_REJECTED_STRICT_TOOLS);
        for index in 0..=10_000 {
            sessions.mark(&format!("session-{index}"));
        }
        assert!(!sessions.contains("session-0"));
        assert!(sessions.contains("session-1") && sessions.contains("session-10000"));
    }
}
