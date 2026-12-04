use devledger_application::ports::{ArchiveFilter, ProjectStore, StoreResult};
use devledger_domain::common::Timestamp;
use devledger_domain::projects::{Project, ProjectId, ProjectName};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension as _, Row, params};

use super::codec::{
    collect_rows, conversion_failure, id_text, opt_id_text, read_id, read_opt_id,
    read_opt_timestamp, read_timestamp,
};
use super::{SqliteStore, require_change};

const COLUMNS: &str =
    "id, name, description, created_at, updated_at, archived_at, primary_repository_id";

fn project_from_row(row: &Row<'_>) -> rusqlite::Result<Project> {
    let name: String = row.get(1)?;
    Ok(Project {
        id: read_id(row, 0)?,
        name: ProjectName::new(&name).map_err(|e| conversion_failure(1, Type::Text, e))?,
        description: row.get(2)?,
        created_at: read_timestamp(row, 3)?,
        updated_at: read_timestamp(row, 4)?,
        archived_at: read_opt_timestamp(row, 5)?,
        primary_repository: read_opt_id(row, 6)?,
    })
}

/// Projects ordered by name. Shared with the export snapshot, which runs it
/// inside a larger read transaction.
pub(super) fn list_in(conn: &Connection, filter: ArchiveFilter) -> rusqlite::Result<Vec<Project>> {
    let include_archived = filter == ArchiveFilter::IncludeArchived;
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM projects WHERE ?1 OR archived_at IS NULL \
         ORDER BY name COLLATE NOCASE, id"
    ))?;
    collect_rows(&mut statement, [include_archived], project_from_row)
}

impl ProjectStore for SqliteStore {
    fn insert_project(&self, project: &Project) -> StoreResult<()> {
        self.with_connection(|conn| {
            conn.execute(
                &format!("INSERT INTO projects ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)"),
                params![
                    id_text(project.id),
                    project.name.as_str(),
                    project.description,
                    project.created_at.unix_millis(),
                    project.updated_at.unix_millis(),
                    project.archived_at.map(Timestamp::unix_millis),
                    opt_id_text(project.primary_repository),
                ],
            )
            .map(|_| ())
        })
    }

    fn update_project(&self, project: &Project) -> StoreResult<()> {
        let changed = self.with_connection(|conn| {
            conn.execute(
                "UPDATE projects SET name = ?2, description = ?3, updated_at = ?4, \
                 archived_at = ?5, primary_repository_id = ?6 WHERE id = ?1",
                params![
                    id_text(project.id),
                    project.name.as_str(),
                    project.description,
                    project.updated_at.unix_millis(),
                    project.archived_at.map(Timestamp::unix_millis),
                    opt_id_text(project.primary_repository),
                ],
            )
        })?;
        require_change(changed, "project")
    }

    fn get_project(&self, id: ProjectId) -> StoreResult<Option<Project>> {
        self.with_connection(|conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM projects WHERE id = ?1"),
                [id_text(id)],
                project_from_row,
            )
            .optional()
        })
    }

    fn list_projects(&self, filter: ArchiveFilter) -> StoreResult<Vec<Project>> {
        self.with_connection(|conn| list_in(conn, filter))
    }
}
