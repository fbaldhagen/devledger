//! Use cases for Kanban boards.

mod order;
mod service;

pub use order::place;
pub use service::{Board, KanbanService};

#[cfg(test)]
mod tests;
