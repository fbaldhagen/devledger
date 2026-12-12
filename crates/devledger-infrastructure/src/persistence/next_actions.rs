//! Persistence of next actions.

use devledger_application::ports::{ActionScope, NextActionStore, StoreResult};
use devledger_domain::common::Timestamp;
use devledger_domain::decisions::DecisionId;
use devledger_domain::kanban::TaskId;
use devledger_domain::next_actions::{ActionTitle, NextAction, NextActionId};
use devledger_domain::projects::ProjectId;
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension as _, Row, params};

use super::codec::{
    conversion_failure, id_text, opt_id_text, read_id, read_opt_id, read_opt_timestamp,
    read_timestamp,
};
use super::{SqliteStore, require_change};

const COLUMNS: &str = "id, title, description, project_id, repository_id, journal_entry_id, \
                       decision_id, completed_at, created_at, updated_at, task_id";

fn action_from_row(row: &Row<'_>) -> rusqlite::Result<NextAction> {
    let title: String = row.get(1)?;
    Ok(NextAction {
        id: read_id(row, 0)?,
        title: ActionTitle::new(&title).map_err(|e| conversion_failure(1, Type::Text, e))?,
        description: row.get(2)?,
        project: read_opt_id(row, 3)?,
        repository: read_opt_id(row, 4)?,
        journal_entry: read_opt_id(row, 5)?,
        decision: read_opt_id(row, 6)?,
        completed_at: read_opt_timestamp(row, 7)?,
        created_at: read_timestamp(row, 8)?,
        updated_at: read_timestamp(row, 9)?,
        task: read_opt_id(row, 10)?,
    })
}

/// The actions in `scope` in the order the port promises. Shared with the
/// export snapshot, which runs it inside a larger read transaction.
pub(super) fn list_in(conn: &Connection, scope: ActionScope) -> rusqlite::Result<Vec<NextAction>> {
    let (filter, value): (&str, Option<String>) = match scope {
        ActionScope::All => ("1 = 1", None),
        ActionScope::Project(id) => ("project_id = ?1", Some(id_text(id))),
        ActionScope::Repository(id) => ("repository_id = ?1", Some(id_text(id))),
        ActionScope::JournalEntry(id) => ("journal_entry_id = ?1", Some(id_text(id))),
        ActionScope::Decision(id) => ("decision_id = ?1", Some(id_text(id))),
        ActionScope::Task(id) => ("task_id = ?1", Some(id_text(id))),
    };
    // Open first, oldest first; then done, newest completion first.
    let sql = format!(
        "SELECT {COLUMNS} FROM next_actions WHERE {filter} \
         ORDER BY completed_at IS NOT NULL, \
                  CASE WHEN completed_at IS NULL THEN created_at END ASC, \
                  completed_at DESC, id ASC"
    );
    let mut statement = conn.prepare_cached(&sql)?;
    let rows = match &value {
        Some(value) => statement.query_map([value], action_from_row)?,
        None => statement.query_map([], action_from_row)?,
    };
    rows.collect()
}

impl NextActionStore for SqliteStore {
    fn insert_action(&self, action: &NextAction) -> StoreResult<()> {
        self.with_connection(|conn| {
            conn.execute(
                &format!(
                    "INSERT INTO next_actions ({COLUMNS}) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"
                ),
                params![
                    id_text(action.id),
                    action.title.as_str(),
                    action.description,
                    opt_id_text(action.project),
                    opt_id_text(action.repository),
                    opt_id_text(action.journal_entry),
                    opt_id_text(action.decision),
                    action.completed_at.map(Timestamp::unix_millis),
                    action.created_at.unix_millis(),
                    action.updated_at.unix_millis(),
                    opt_id_text(action.task),
                ],
            )
            .map(|_| ())
        })
    }

    fn update_action(&self, action: &NextAction) -> StoreResult<()> {
        let changed = self.with_connection(|conn| {
            conn.execute(
                "UPDATE next_actions SET title = ?2, description = ?3, project_id = ?4, \
                 repository_id = ?5, journal_entry_id = ?6, decision_id = ?7, \
                 completed_at = ?8, updated_at = ?9, task_id = ?10 WHERE id = ?1",
                params![
                    id_text(action.id),
                    action.title.as_str(),
                    action.description,
                    opt_id_text(action.project),
                    opt_id_text(action.repository),
                    opt_id_text(action.journal_entry),
                    opt_id_text(action.decision),
                    action.completed_at.map(Timestamp::unix_millis),
                    action.updated_at.unix_millis(),
                    opt_id_text(action.task),
                ],
            )
        })?;
        require_change(changed, "next action")
    }

    fn delete_action(&self, id: NextActionId) -> StoreResult<()> {
        let changed = self.with_connection(|conn| {
            conn.execute("DELETE FROM next_actions WHERE id = ?1", [id_text(id)])
        })?;
        require_change(changed, "next action")
    }

    fn get_action(&self, id: NextActionId) -> StoreResult<Option<NextAction>> {
        self.with_connection(|conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM next_actions WHERE id = ?1"),
                [id_text(id)],
                action_from_row,
            )
            .optional()
        })
    }

    fn list_actions(&self, scope: ActionScope) -> StoreResult<Vec<NextAction>> {
        self.with_connection(|conn| list_in(conn, scope))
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

    fn task_project(&self, task: TaskId) -> StoreResult<Option<ProjectId>> {
        self.with_connection(|conn| {
            let text: Option<String> = conn
                .query_row(
                    "SELECT c.project_id FROM board_tasks t \
                     JOIN board_columns c ON c.id = t.column_id WHERE t.id = ?1",
                    [id_text(task)],
                    |row| row.get(0),
                )
                .optional()?;
            text.map(|t| t.parse().map_err(|e| conversion_failure(0, Type::Text, e)))
                .transpose()
        })
    }
}
