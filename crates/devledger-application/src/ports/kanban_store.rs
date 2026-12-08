use devledger_domain::decisions::DecisionId;
use devledger_domain::kanban::{Column, ColumnId, Task, TaskId};
use devledger_domain::projects::ProjectId;

use super::StoreResult;

/// Persistence of boards: columns and tasks.
///
/// **Order is part of the contract.** Columns are listed left to right and
/// tasks top to bottom; the store keeps that order, so the domain types carry
/// no position field. New columns and tasks are added at the end. An index
/// past the end means "last".
pub trait KanbanStore: Send + Sync {
    /// Stores `columns` as the project's first columns, but only if it has
    /// none yet, all or nothing. Returns whether it did. `Conflict` if the
    /// project does not exist.
    fn seed_columns(&self, project: ProjectId, columns: &[Column]) -> StoreResult<bool>;

    /// The project's columns, left to right.
    fn list_columns(&self, project: ProjectId) -> StoreResult<Vec<Column>>;

    fn get_column(&self, id: ColumnId) -> StoreResult<Option<Column>>;

    /// Adds a column at the end. `Conflict` if the project does not exist or
    /// already has a column with exactly this name.
    fn insert_column(&self, column: &Column) -> StoreResult<()>;

    /// Replaces a column's name and change time (never its project or place).
    /// `NotFound` if it does not exist.
    fn update_column(&self, column: &Column) -> StoreResult<()>;

    /// Moves a column to `index` among its project's columns.
    /// `NotFound` if it does not exist.
    fn move_column(&self, id: ColumnId, index: usize) -> StoreResult<()>;

    /// Deletes a column. `NotFound` if it does not exist; `Conflict` if it
    /// still holds tasks (nothing is ever deleted with it).
    fn delete_column(&self, id: ColumnId) -> StoreResult<()>;

    /// Every task on the project's board: column by column in column order,
    /// each column's tasks top to bottom.
    fn list_tasks(&self, project: ProjectId) -> StoreResult<Vec<Task>>;

    fn get_task(&self, id: TaskId) -> StoreResult<Option<Task>>;

    /// Adds a task at the bottom of its column. `Conflict` if the column,
    /// repository, journal entry or decision it names does not exist.
    fn insert_task(&self, task: &Task) -> StoreResult<()>;

    /// Replaces a task's content (never its column or place). `NotFound` if
    /// it does not exist; `Conflict` as for [`insert_task`](Self::insert_task).
    fn update_task(&self, task: &Task) -> StoreResult<()>;

    /// Moves a task to `index` among the tasks of `column` (which may be its
    /// own column). Does not change the task's content or "changed" time.
    /// `NotFound` if the task does not exist; `Conflict` if the column does not.
    fn move_task(&self, id: TaskId, column: ColumnId, index: usize) -> StoreResult<()>;

    /// Deletes a task. `NotFound` if it does not exist.
    fn delete_task(&self, id: TaskId) -> StoreResult<()>;

    /// The project a decision belongs to, or `None` if there is no such
    /// decision. Needed to keep a task and its decision in one project.
    fn decision_project(&self, decision: DecisionId) -> StoreResult<Option<ProjectId>>;
}
