//! Extensions (upstream `core/extensions/*`): TypeScript and JavaScript extensions run unchanged
//! on the embedded pi-js runtime, one runtime per session. JavaScript host modules port the
//! upstream API and event runner; host operations in Rust reach the session, models, and UI.

pub mod autocomplete;
pub mod backend;
mod builtin_render;
pub mod component;
pub(crate) mod convert;
pub mod inline;
pub mod loader;
mod login_bridge;
mod modules;
mod native_provider;
mod ops;
mod ops_ai;
mod ops_async;
mod ops_builtins;
mod ops_host;
mod ops_sdk;
mod ops_sdk_create;
mod ops_sdk_model_runtime;
mod ops_sdk_packages;
mod ops_sdk_resources;
mod ops_sdk_settings;
mod ops_sdk_storage;
mod ops_session;
mod ops_ui;
mod pending_namespaces;
mod provider;
mod provider_hooks;
pub mod registry;
#[cfg(test)]
mod registry_flush_tests;
mod replace;
#[cfg(test)]
mod retained_tests;
pub mod rpc;
pub mod runner;
#[cfg(test)]
mod sdk_settings_tests;
mod session;
#[cfg(test)]
mod session_entries_tests;
pub(crate) mod shell;
pub(crate) mod startup_output;
pub mod tool;
mod tui_hooks;
pub mod vendor;

pub use component::{ComponentFactory, ComponentKind, CustomRequest, JsComponent};
pub use inline::{InlineExtension, inline_path};
pub use loader::{LoadEntry, discover_extensions_in_dir, load_entries, resolve_extension_entries};
pub use registry::{
    BuiltinReplacement, CommandInfo, FlagInfo, LoadedExtension, Registry, ShortcutInfo, ToolDescriptor,
};
pub use runner::{
    ExtensionBindings, ExtensionError, ExtensionErrorFn, ExtensionLoadError, ExtensionRunner, ShutdownFn,
};
pub(crate) use session::load_with_flags;
pub use session::{LoadOptions, LoadedExtensions, load_extensions, load_extensions_after, load_extensions_unfinished};
pub use tool::ExtensionTool;
pub(crate) use tui_hooks::HOOK_LIMIT;
pub use tui_hooks::{MESSAGE_DISPLAY_LIMIT, TerminalInputVerdict, ToolRenderRequest, ToolRendererInfo};
