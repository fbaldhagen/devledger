//! The Git Explorer: commit graph, references, commit details and diffs.
//!
//! Split so that everything testable without a display is separate from
//! widgets: [`geometry`] (what to draw for a graph row), [`palette`] (colours)
//! and [`text`] (wording and diff formatting).

mod commit_list;
mod details;
pub mod geometry;
pub mod palette;
pub mod text;
mod view;

pub use commit_list::{CommitList, Decoration};
pub use details::{DetailsPane, FileTarget};
pub use view::ExplorerView;
