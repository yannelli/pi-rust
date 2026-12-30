//! The integration tests, built as one test binary.

mod support;

mod conformance;
mod differential;
mod remote;
mod ssh;
mod ssh_external;
mod staged_writes;
#[cfg(unix)]
mod startup_errors;
mod terminal;
