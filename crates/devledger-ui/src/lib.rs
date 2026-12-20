//! GTK 4 presentation layer.
//!
//! Widgets, windows and view state live here and nowhere else. Business rules
//! belong in `devledger-domain`; orchestration in `devledger-application`.
//!
//! Conventions:
//! - Views are plain structs that own their widgets and wire signal handlers
//!   in a constructor. Long-lived views are held in `Rc` and shared with
//!   closures; they live as long as the window, so the reference cycles that
//!   creates are deliberate and bounded.
//! - Every call into a use case goes through [`UiContext::call`], which runs
//!   it on a worker thread and returns the result on the GTK main thread.
//! - Pure logic (section model, error messages) is kept free of widgets so it
//!   can be unit-tested without a display.

mod action_roles;
mod actions;
mod app;
mod backup;
mod board;
mod board_colors;
pub mod bridge;
mod commit_menu;
mod components;
mod context;
mod decisions;
mod errors;
mod explorer;
mod format;
mod inventory;
mod journal;
mod landing;
mod links;
mod markdown;
mod markdown_view;
mod navigation;
mod navigator;
mod overview;
mod remote;
mod scan;
mod search;
mod search_palette;
mod status_text;
mod style;
mod text;
mod theme;
mod views;
mod window;

pub use app::{APPLICATION_ID, run};
