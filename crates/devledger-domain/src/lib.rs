//! Core DevLedger business concepts and rules.
//!
//! This crate must stay free of GTK, `SQLite`, HTTP clients and process
//! execution. See `docs/architecture/overview.md` for the dependency rules.

pub mod common;
pub mod decisions;
pub mod discovery;
pub mod git;
pub mod journal;
pub mod kanban;
pub mod next_actions;
pub mod projects;
pub mod repositories;
