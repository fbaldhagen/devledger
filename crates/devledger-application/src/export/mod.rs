//! Export and backup of the notes a person has written (ADR 0017).
//!
//! An export is a folder of Markdown files plus a `manifest.json`; a backup
//! is a verified copy of the SQLite database. Building the files is pure
//! (this module); reading the data and writing to disk are ports.

mod bundle;
mod civil;
mod manifest;
mod names;
mod render;
mod service;

pub use bundle::build_bundle;
pub use civil::Civil;
pub use service::{BackupReport, ExportReport, ExportService, backup_file_name};

#[cfg(test)]
mod tests;
