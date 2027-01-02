//! The integration tests, built as one test binary.

#[path = "acme-server.rs"]
mod acme_server;
mod comparison;
#[path = "configured-runtime.rs"]
mod configured_runtime;
#[path = "documentation-audit.rs"]
mod documentation_audit;
mod harness;
mod plan;
#[path = "prompt-templates.rs"]
mod prompt_templates;
mod report;
