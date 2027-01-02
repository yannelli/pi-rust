//! Extension integration tests: upstream example extensions and temporary extensions run on
//! the embedded JavaScript runtime against sessions over the faux provider.

mod api;
mod boundary;
mod branch_cache;
mod component_capture;
mod engines;
mod events;
mod examples;
mod examples_more;
mod exec;
mod file_operations;
pub(crate) mod harness;
mod hook_events;
mod host;
mod load_contracts;
mod loading;
mod mcp_call;
mod mcp_elicitation;
mod native;
mod native_contracts;
mod native_provider;
mod native_usage;
mod oauth_builtin;
mod pending_namespaces;
mod provider;
mod provider_compose;
mod provider_hooks;
mod reaches_tools;
mod runtime;
#[cfg(unix)]
mod shell_session_env;
mod theme;
mod tree_overlap;

use crate::agent_session::{http_mock, mcp_fake};
use crate::interactive::watchdog;
