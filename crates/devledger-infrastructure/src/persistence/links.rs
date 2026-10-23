use devledger_application::ports::{ProjectLinkStore, StoreResult};
use devledger_domain::projects::{ProjectId, ProjectRepositoryLink};
use devledger_domain::repositories::RepositoryId;
use rusqlite::types::Type;
use rusqlite::{Row, params};

use super::codec::{collect_rows, conversion_failure, id_text, read_id};
use super::{SqliteStore, require_change};

const COLUMNS: &str = "project_id, repository_id, role, position";

fn link_from_row(row: &Row<'_>) -> rusqlite::Result<ProjectRepositoryLink> {
    let position: i64 = row.get(3)?;
    Ok(ProjectRepositoryLink {
        project_id: read_id(row, 0)?,
        repository_id: read_id(row, 1)?,
        role: row.get(2)?,
        position: u32::try_from(position).map_err(|e| conversion_failure(3, Type::Integer, e))?,
    })
}

impl ProjectLinkStore for SqliteStore {
    fn insert_link(&self, link: &ProjectRepositoryLink) -> StoreResult<()> {
        self.with_connection(|conn| {
            conn.execute(
                &format!("INSERT INTO project_repositories ({COLUMNS}) VALUES (?1, ?2, ?3, ?4)"),
                params![
                    id_text(link.project_id),
                    id_text(link.repository_id),
                    link.role,
                    i64::from(link.position),
                ],
            )
            .map(|_| ())
        })
    }

    fn delete_link(&self, project: ProjectId, repository: RepositoryId) -> StoreResult<()> {
        let changed = self.with_connection(|conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "UPDATE projects SET primary_repository_id = NULL \
                 WHERE id = ?1 AND primary_repository_id = ?2",
                [id_text(project), id_text(repository)],
            )?;
            let changed = tx.execute(
                "DELETE FROM project_repositories WHERE project_id = ?1 AND repository_id = ?2",
                [id_text(project), id_text(repository)],
            )?;
            tx.commit()?;
            Ok(changed)
        })?;
        require_change(changed, "link")
    }

    fn list_links_for_project(
        &self,
        project: ProjectId,
    ) -> StoreResult<Vec<ProjectRepositoryLink>> {
        self.with_connection(|conn| {
            let mut statement = conn.prepare_cached(&format!(
                "SELECT {COLUMNS} FROM project_repositories WHERE project_id = ?1 \
                 ORDER BY position, repository_id"
            ))?;
            collect_rows(&mut statement, [id_text(project)], link_from_row)
        })
    }

    fn list_links_for_repository(
        &self,
        repository: RepositoryId,
    ) -> StoreResult<Vec<ProjectRepositoryLink>> {
        self.with_connection(|conn| {
            let mut statement = conn.prepare_cached(&format!(
                "SELECT {COLUMNS} FROM project_repositories WHERE repository_id = ?1 \
                 ORDER BY project_id"
            ))?;
            collect_rows(&mut statement, [id_text(repository)], link_from_row)
        })
    }
}
