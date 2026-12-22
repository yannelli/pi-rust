//! Provider state kept per session (upstream `session-resources.ts`), freed when a session ends.

/// Free the provider state of `session_id`, or of every session without one.
pub fn cleanup_session_resources(session_id: Option<&str>) {
    crate::providers::openai_codex::close_websocket_sessions(session_id);
    crate::providers::strict_tool_rejections::forget_strict_tool_rejections(session_id);
}
