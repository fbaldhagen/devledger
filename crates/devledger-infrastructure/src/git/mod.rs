//! Git integration through the `git` command-line program.
//!
//! The CLI is used because it exposes the repository's real behaviour and
//! supports every repository layout. Everything that touches a process lives
//! in [`runner`]; everything that interprets output is a pure function in
//! [`parse`], so it can be tested without Git.

pub mod askpass;
mod cli;
mod fetch;
mod history;
mod history_parse;
mod operation;
mod parse;
mod runner;

pub use cli::{GitCli, GitCliConfig, MIN_GIT_VERSION};
