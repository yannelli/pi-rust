//! The wrapper counts toward first-line columns in QuickJS stack traces.

pub const PREFIX: &str = "(function (module, exports, require, native, internal) { \"use strict\"; ";
pub const SUFFIX: &str = "\n})";
