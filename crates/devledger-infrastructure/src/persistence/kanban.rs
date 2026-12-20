//! Persistence of boards: columns and tasks.

use devledger_application::kanban::place;
use devledger_application::ports::{KanbanStore, StoreError, StoreResult};
use devledger_domain::decisions::DecisionId;
use devledger_domain::kanban::{
    Column, ColumnColor, ColumnId, ColumnName, Task, TaskId, TaskTitle,
};
use devledger_domain::projects::ProjectId;
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension as _, Row, params};

use super::codec::{
    conversion_failure, id_text, opt_id_text, read_id, read_opt_id, read_timestamp,
};
use super::{SqliteStore, require_change};

const COLUMN_FIELDS: &str = "id, project_id, name, position, created_at, updated_at, color";
const TASK_FIELDS: &str = "id, column_id, title, description, repository_id, journal_entry_id, \
                           decision_id, position, created_at, updated_at";

fn column_from_row(row: &Row<'_>) -> rusqlite::Result<Column> {
    let name: String = row.get(2)?;
    let color = match row.get::<_, Option<String>>(6)? {
        None => None,
        Some(text) => Some(ColumnColor::parse(&text).ok_or_else(|| {
            conversion_failure(
                6,
                Type::Text,
                std::io::Error::other("unknown column colour"),
            )
        })?),
    };
    Ok(Column {
        id: read_id(row, 0)?,
        project: read_id(row, 1)?,
        name: ColumnName::new(&name).map_err(|e| conversion_failure(2, Type::Text, e))?,
        color,
        created_at: read_timestamp(row, 4)?,
        updated_at: read_timestamp(row, 5)?,
    })
}

fn task_from_row(row: &Row<'_>) -> rusqlite::Result<Task> {
    let title: String = row.get(2)?;
    Ok(Task {
        id: read_id(row, 0)?,
        column: read_id(row, 1)?,
        title: TaskTitle::new(&title).map_err(|e| conversion_failure(2, Type::Text, e))?,
        description: row.get(3)?,
        repository: read_opt_id(row, 4)?,
        journal_entry: read_opt_id(row, 5)?,
        decision: read_opt_id(row, 6)?,
        created_at: read_timestamp(row, 8)?,
        updated_at: read_timestamp(row, 9)?,
    })
}

fn insert_column_in(conn: &Connection, column: &Column) -> rusqlite::Result<()> {
    // The position is read in the same statement, so nothing can slip between
    // "how many are there" and "add one".
    conn.execute(
        &format!(
            "INSERT INTO board_columns ({COLUMN_FIELDS}) VALUES (?1, ?2, ?3, \
             (SELECT COALESCE(MAX(position) + 1, 0) FROM board_columns WHERE project_id = ?2), \
             ?4, ?5, ?6)"
        ),
        params![
            id_text(column.id),
            id_text(column.project),
            column.name.as_str(),
            column.created_at.unix_millis(),
            column.updated_at.unix_millis(),
            column.color.map(ColumnColor::as_str),
        ],
    )
    .map(|_| ())
}

/// Writes `ids` as positions 0, 1, 2, ... in `table`.
fn write_positions(tx: &Connection, table: &str, ids: &[String]) -> rusqlite::Result<()> {
    let mut statement =
        tx.prepare_cached(&format!("UPDATE {table} SET position = ?2 WHERE id = ?1"))?;
    for (position, id) in ids.iter().enumerate() {
        let position = i64::try_from(position).unwrap_or(i64::MAX);
        statement.execute(params![id, position])?;
    }
    Ok(())
}

fn ids_of(conn: &Connection, sql: &str, parameter: &str) -> rusqlite::Result<Vec<String>> {
    let mut statement = conn.prepare_cached(sql)?;
    statement
        .query_map([parameter], |row| row.get(0))?
        .collect()
}

impl KanbanStore for SqliteStore {
    fn seed_columns(&self, project: ProjectId, columns: &[Column]) -> StoreResult<bool> {
        self.with_connection(|conn| {
            let tx = conn.transaction()?;
            let existing: i64 = tx.query_row(
                "SELECT COUNT(*) FROM board_columns WHERE project_id = ?1",
                [id_text(project)],
                |row| row.get(0),
            )?;
            if existing > 0 {
                return Ok(false);
            }
            for column in columns {
                insert_column_in(&tx, column)?;
            }
            tx.commit()?;
            Ok(true)
        })
    }

    fn list_columns(&self, project: ProjectId) -> StoreResult<Vec<Column>> {
        self.with_connection(|conn| {
            let mut statement = conn.prepare_cached(&format!(
                "SELECT {COLUMN_FIELDS} FROM board_columns WHERE project_id = ?1 \
                 ORDER BY position, id"
            ))?;
            statement
                .query_map([id_text(project)], column_from_row)?
                .collect()
        })
    }

    fn get_column(&self, id: ColumnId) -> StoreResult<Option<Column>> {
        self.with_connection(|conn| {
            conn.query_row(
                &format!("SELECT {COLUMN_FIELDS} FROM board_columns WHERE id = ?1"),
                [id_text(id)],
                column_from_row,
            )
            .optional()
        })
    }

    fn insert_column(&self, column: &Column) -> StoreResult<()> {
        self.with_connection(|conn| insert_column_in(conn, column))
    }

    fn update_column(&self, column: &Column) -> StoreResult<()> {
        // The project and the position are deliberately not in this statement.
        let changed = self.with_connection(|conn| {
            conn.execute(
                "UPDATE board_columns SET name = ?2, updated_at = ?3, color = ?4 WHERE id = ?1",
                params![
                    id_text(column.id),
                    column.name.as_str(),
                    column.updated_at.unix_millis(),
                    column.color.map(ColumnColor::as_str),
                ],
            )
        })?;
        require_change(changed, "column")
    }

    fn move_column(&self, id: ColumnId, index: usize) -> StoreResult<()> {
        self.with_connection(|conn| {
            let tx = conn.transaction()?;
            let id = id_text(id);
            let project: Option<String> = tx
                .query_row(
                    "SELECT project_id FROM board_columns WHERE id = ?1",
                    [&id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(project) = project else {
                return Ok(Err(StoreError::NotFound { entity: "column" }));
            };
            let mut order = ids_of(
                &tx,
                "SELECT id FROM board_columns WHERE project_id = ?1 ORDER BY position, id",
                &project,
            )?;
            place(&mut order, id, index);
            write_positions(&tx, "board_columns", &order)?;
            tx.commit()?;
            Ok(Ok(()))
        })?
    }

    fn delete_column(&self, id: ColumnId) -> StoreResult<()> {
        // A column that still holds tasks is refused by the foreign key.
        let changed = self.with_connection(|conn| {
            conn.execute("DELETE FROM board_columns WHERE id = ?1", [id_text(id)])
        })?;
        require_change(changed, "column")
    }

    fn list_tasks(&self, project: ProjectId) -> StoreResult<Vec<Task>> {
        self.with_connection(|conn| list_tasks_in(conn, project))
    }

    fn get_task(&self, id: TaskId) -> StoreResult<Option<Task>> {
        self.with_connection(|conn| {
            conn.query_row(
                &format!("SELECT {TASK_FIELDS} FROM board_tasks WHERE id = ?1"),
                [id_text(id)],
                task_from_row,
            )
            .optional()
        })
    }

    fn insert_task(&self, task: &Task) -> StoreResult<()> {
        self.with_connection(|conn| {
            conn.execute(
                &format!(
                    "INSERT INTO board_tasks ({TASK_FIELDS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, \
                     (SELECT COALESCE(MAX(position) + 1, 0) FROM board_tasks WHERE column_id = ?2), \
                     ?8, ?9)"
                ),
                params![
                    id_text(task.id),
                    id_text(task.column),
                    task.title.as_str(),
                    task.description,
                    opt_id_text(task.repository),
                    opt_id_text(task.journal_entry),
                    opt_id_text(task.decision),
                    task.created_at.unix_millis(),
                    task.updated_at.unix_millis(),
                ],
            )
            .map(|_| ())
        })
    }

    fn update_task(&self, task: &Task) -> StoreResult<()> {
        // The column and the position are deliberately not in this statement.
        let changed = self.with_connection(|conn| {
            conn.execute(
                "UPDATE board_tasks SET title = ?2, description = ?3, repository_id = ?4, \
                 journal_entry_id = ?5, decision_id = ?6, updated_at = ?7 WHERE id = ?1",
                params![
                    id_text(task.id),
                    task.title.as_str(),
                    task.description,
                    opt_id_text(task.repository),
                    opt_id_text(task.journal_entry),
                    opt_id_text(task.decision),
                    task.updated_at.unix_millis(),
                ],
            )
        })?;
        require_change(changed, "task")
    }

    fn move_task(&self, id: TaskId, column: ColumnId, index: usize) -> StoreResult<()> {
        self.with_connection(|conn| {
            let tx = conn.transaction()?;
            let (id, column) = (id_text(id), id_text(column));
            let exists = |sql: &str, key: &str| -> rusqlite::Result<bool> {
                tx.query_row(sql, [key], |_| Ok(()))
                    .optional()
                    .map(|r| r.is_some())
            };
            if !exists("SELECT 1 FROM board_tasks WHERE id = ?1", &id)? {
                return Ok(Err(StoreError::NotFound { entity: "task" }));
            }
            if !exists("SELECT 1 FROM board_columns WHERE id = ?1", &column)? {
                return Ok(Err(StoreError::Conflict {
                    reason: "the column does not exist",
                }));
            }
            // Only the target column's positions are rewritten; the column the
            // task leaves keeps a harmless gap.
            tx.execute(
                "UPDATE board_tasks SET column_id = ?2 WHERE id = ?1",
                params![id, column],
            )?;
            let mut order = ids_of(
                &tx,
                "SELECT id FROM board_tasks WHERE column_id = ?1 ORDER BY position, id",
                &column,
            )?;
            place(&mut order, id, index);
            write_positions(&tx, "board_tasks", &order)?;
            tx.commit()?;
            Ok(Ok(()))
        })?
    }

    fn delete_task(&self, id: TaskId) -> StoreResult<()> {
        let changed = self.with_connection(|conn| {
            conn.execute("DELETE FROM board_tasks WHERE id = ?1", [id_text(id)])
        })?;
        require_change(changed, "task")
    }

    fn decision_project(&self, decision: DecisionId) -> StoreResult<Option<ProjectId>> {
        self.with_connection(|conn| {
            let text: Option<String> = conn
                .query_row(
                    "SELECT project_id FROM architectural_decisions WHERE id = ?1",
                    [id_text(decision)],
                    |row| row.get(0),
                )
                .optional()?;
            text.map(|t| t.parse().map_err(|e| conversion_failure(0, Type::Text, e)))
                .transpose()
        })
    }
}

fn list_tasks_in(conn: &Connection, project: ProjectId) -> rusqlite::Result<Vec<Task>> {
    let fields = TASK_FIELDS
        .split(", ")
        .map(|f| format!("t.{f}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {fields} FROM board_tasks t JOIN board_columns c ON c.id = t.column_id \
         WHERE c.project_id = ?1 ORDER BY c.position, c.id, t.position, t.id"
    ))?;
    statement
        .query_map([id_text(project)], task_from_row)?
        .collect()
}
