use std::sync::Arc;

use devledger_domain::kanban::{
    Column, ColumnColor, ColumnId, ColumnName, DEFAULT_COLUMNS, KanbanError, MAX_COLUMNS, Task,
    TaskId, TaskInput,
};
use devledger_domain::projects::ProjectId;

use crate::error::{ApplicationError, ApplicationResult};
use crate::ports::{Clock, KanbanStore};

/// A project's board as one read: the columns left to right and every task
/// in column order, each column's tasks top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    pub columns: Vec<Column>,
    pub tasks: Vec<Task>,
}

impl Board {
    /// The tasks of `column`, top to bottom.
    pub fn tasks_in(&self, column: ColumnId) -> impl Iterator<Item = &Task> {
        self.tasks.iter().filter(move |task| task.column == column)
    }
}

/// Use cases for boards.
///
/// All methods are synchronous and touch SQLite; call them from the UI
/// through the blocking-work helper, like the other CRUD services.
#[derive(Clone)]
pub struct KanbanService {
    store: Arc<dyn KanbanStore>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for KanbanService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KanbanService").finish_non_exhaustive()
    }
}

impl KanbanService {
    #[must_use]
    pub fn new(store: Arc<dyn KanbanStore>, clock: Arc<dyn Clock>) -> Self {
        Self { store, clock }
    }

    /// The project's board. A project that has never had one gets the
    /// default columns first (once; a board always keeps at least one column,
    /// so this cannot happen again).
    pub fn board(&self, project: ProjectId) -> ApplicationResult<Board> {
        let mut columns = self.store.list_columns(project)?;
        if columns.is_empty() {
            let now = self.clock.now();
            let defaults = DEFAULT_COLUMNS
                .iter()
                .map(|name| Column::create(project, name, now))
                .collect::<Result<Vec<_>, _>>()?;
            self.store.seed_columns(project, &defaults)?;
            columns = self.store.list_columns(project)?;
        }
        let tasks = self.store.list_tasks(project)?;
        Ok(Board { columns, tasks })
    }

    /// Adds a column at the right-hand end.
    pub fn add_column(&self, project: ProjectId, name: &str) -> ApplicationResult<Column> {
        let column = Column::create(project, name, self.clock.now())?;
        let existing = self.store.list_columns(project)?;
        if existing.len() >= MAX_COLUMNS {
            return Err(KanbanError::TooManyColumns { max: MAX_COLUMNS }.into());
        }
        refuse_duplicate(&existing, &column.name, None)?;
        self.store.insert_column(&column)?;
        Ok(column)
    }

    /// Renames a column; saving the same name writes nothing.
    pub fn rename_column(&self, id: ColumnId, name: &str) -> ApplicationResult<Column> {
        let mut column = self.column(id)?;
        let new_name = ColumnName::new(name)?;
        let siblings = self.store.list_columns(column.project)?;
        refuse_duplicate(&siblings, &new_name, Some(id))?;
        if column.rename(name, self.clock.now())? {
            self.store.update_column(&column)?;
        }
        Ok(column)
    }

    /// Sets a column's colour, or clears it with `None`; choosing the colour
    /// it already has writes nothing.
    pub fn color_column(
        &self,
        id: ColumnId,
        color: Option<ColumnColor>,
    ) -> ApplicationResult<Column> {
        let mut column = self.column(id)?;
        if column.set_color(color, self.clock.now()) {
            self.store.update_column(&column)?;
        }
        Ok(column)
    }

    /// Moves a column to `index` among its project's columns.
    pub fn move_column(&self, id: ColumnId, index: usize) -> ApplicationResult<()> {
        self.column(id)?;
        Ok(self.store.move_column(id, index)?)
    }

    /// Deletes an empty column. A column with tasks, or the board's last
    /// column, is refused: nothing is ever thrown away with it.
    pub fn delete_column(&self, id: ColumnId) -> ApplicationResult<()> {
        let column = self.column(id)?;
        if self.store.list_columns(column.project)?.len() <= 1 {
            return Err(KanbanError::LastColumn.into());
        }
        let holds_tasks = self
            .store
            .list_tasks(column.project)?
            .iter()
            .any(|task| task.column == id);
        if holds_tasks {
            return Err(KanbanError::ColumnNotEmpty.into());
        }
        Ok(self.store.delete_column(id)?)
    }

    /// Adds a task at the bottom of `column`.
    pub fn add_task(&self, column: ColumnId, input: &TaskInput) -> ApplicationResult<Task> {
        let project = self.column(column)?.project;
        self.check_decision(project, input)?;
        let task = Task::create(column, input, self.clock.now())?;
        self.store.insert_task(&task)?;
        Ok(task)
    }

    /// Replaces a task's content. The "changed" time moves only if something
    /// really differs, and saving an unchanged task writes nothing.
    pub fn update_task(&self, id: TaskId, input: &TaskInput) -> ApplicationResult<Task> {
        let mut task = self.task(id)?;
        let project = self.column(task.column)?.project;
        self.check_decision(project, input)?;
        if task.revise(input, self.clock.now())? {
            self.store.update_task(&task)?;
        }
        Ok(task)
    }

    /// Moves a task to `index` in `column`: another place in its own column,
    /// or a column of the same project.
    pub fn move_task(&self, id: TaskId, column: ColumnId, index: usize) -> ApplicationResult<()> {
        let task = self.task(id)?;
        let from = self.column(task.column)?;
        let to = self.column(column)?;
        if from.project != to.project {
            return Err(KanbanError::ColumnInOtherProject.into());
        }
        Ok(self.store.move_task(id, column, index)?)
    }

    pub fn delete_task(&self, id: TaskId) -> ApplicationResult<()> {
        Ok(self.store.delete_task(id)?)
    }

    /// One task, or `None` if there is no such task.
    pub fn get_task(&self, id: TaskId) -> ApplicationResult<Option<Task>> {
        Ok(self.store.get_task(id)?)
    }

    fn column(&self, id: ColumnId) -> ApplicationResult<Column> {
        self.store
            .get_column(id)?
            .ok_or(ApplicationError::NotFound { entity: "column" })
    }

    fn task(&self, id: TaskId) -> ApplicationResult<Task> {
        self.store
            .get_task(id)?
            .ok_or(ApplicationError::NotFound { entity: "task" })
    }

    /// A decision belongs to a project, and a board is a project's: a task
    /// can only name a decision of its own project.
    fn check_decision(&self, project: ProjectId, input: &TaskInput) -> ApplicationResult<()> {
        let Some(decision) = input.decision else {
            return Ok(());
        };
        match self.store.decision_project(decision)? {
            None => Err(ApplicationError::NotFound { entity: "decision" }),
            Some(owner) if owner != project => Err(KanbanError::DecisionInOtherProject.into()),
            Some(_) => Ok(()),
        }
    }
}

/// Refuses `name` if a column other than `except` already has it.
fn refuse_duplicate(
    columns: &[Column],
    name: &ColumnName,
    except: Option<ColumnId>,
) -> Result<(), KanbanError> {
    let taken = columns
        .iter()
        .any(|column| Some(column.id) != except && column.name.same_as(name));
    if taken {
        Err(KanbanError::DuplicateColumnName)
    } else {
        Ok(())
    }
}
