//! Kanban boards: one board per project, made of ordered columns holding
//! ordered tasks. A task is its own thing; it is not a next action.

mod column;
mod error;
mod task;
mod title;

pub use column::{
    Column, ColumnColor, ColumnId, ColumnName, DEFAULT_COLUMNS, MAX_COLUMN_NAME_CHARS, MAX_COLUMNS,
};
pub use error::KanbanError;
pub use task::{MAX_DESCRIPTION_BYTES, Task, TaskId, TaskInput};
pub use title::{MAX_TITLE_CHARS, TaskTitle};
