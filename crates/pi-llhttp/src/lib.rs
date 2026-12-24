//! llhttp 9.3.0, the HTTP/1 parser of Node 22 (`process.versions.llhttp`), built from
//! `vendor/llhttp`, with a safe wrapper that dispatches its callbacks to a Rust trait.

mod ffi;
mod parser;

pub use parser::{Busy, Callbacks, Executed, Kind, Parser, errno_name, method_name};

/// The llhttp release in `vendor/llhttp`.
pub const VERSION: &str = "9.3.0";

/// llhttp error numbers that callers act on.
pub mod errno {
    pub const OK: i32 = 0;
    pub const INVALID_EOF_STATE: i32 = 14;
    pub const PAUSED: i32 = 21;
    pub const PAUSED_UPGRADE: i32 = 22;
    pub const USER: i32 = 24;
}

#[cfg(test)]
mod tests;
