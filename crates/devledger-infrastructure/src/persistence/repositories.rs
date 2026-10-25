use devledger_application::ports::{RepositoryStore, StoreResult};
use devledger_domain::common::Timestamp;
use devledger_domain::repositories::{
    Provider, RemoteRepository, Repository, RepositoryId, RepositoryName, Visibility,
};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension as _, Row, params};

use super::codec::{
    collect_rows, conversion_failure, id_text, read_id, read_opt_parsed, read_opt_timestamp,
    read_timestamp,
};
use super::{SqliteStore, require_change};

const COLUMNS: &str = "id, name, description, provider, remote_id, owner, remote_url, \
                       visibility, default_branch, last_synced_at, created_at, updated_at";

fn repository_from_row(row: &Row<'_>) -> rusqlite::Result<Repository> {
    let name: String = row.get(1)?;
    let provider: Option<Provider> = read_opt_parsed(row, 3)?;

    let remote = match provider {
        None => None,
        Some(provider) => {
            let owner: Option<String> = row.get(5)?;
            Some(RemoteRepository {
                provider,
                remote_id: row.get(4)?,
                // The schema guarantees an owner whenever a provider is set.
                owner: owner.ok_or(rusqlite::Error::InvalidColumnType(
                    5,
                    "owner".into(),
                    Type::Null,
                ))?,
                url: row.get(6)?,
                visibility: read_opt_parsed::<Visibility>(row, 7)?,
                default_branch: row.get(8)?,
                last_synced_at: read_opt_timestamp(row, 9)?,
            })
        }
    };

    Ok(Repository {
        id: read_id(row, 0)?,
        name: RepositoryName::new(&name).map_err(|e| conversion_failure(1, Type::Text, e))?,
        description: row.get(2)?,
        remote,
        created_at: read_timestamp(row, 10)?,
        updated_at: read_timestamp(row, 11)?,
    })
}

/// Inserts a repository; shared with transactional callers.
pub(super) fn insert(conn: &Connection, repository: &Repository) -> rusqlite::Result<usize> {
    let remote = repository.remote.as_ref();
    conn.execute(
        &format!(
            "INSERT INTO repositories ({COLUMNS}) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)"
        ),
        params![
            id_text(repository.id),
            repository.name.as_str(),
            repository.description,
            remote.map(|r| r.provider.as_str()),
            remote.and_then(|r| r.remote_id.as_deref()),
            remote.map(|r| r.owner.as_str()),
            remote.and_then(|r| r.url.as_deref()),
            remote.and_then(|r| r.visibility).map(Visibility::as_str),
            remote.and_then(|r| r.default_branch.as_deref()),
            remote
                .and_then(|r| r.last_synced_at)
                .map(Timestamp::unix_millis),
            repository.created_at.unix_millis(),
            repository.updated_at.unix_millis(),
        ],
    )
}

impl RepositoryStore for SqliteStore {
    fn insert_repository(&self, repository: &Repository) -> StoreResult<()> {
        self.with_connection(|conn| insert(conn, repository).map(|_| ()))
    }

    fn update_repository(&self, repository: &Repository) -> StoreResult<()> {
        let changed = self.with_connection(|conn| {
            let remote = repository.remote.as_ref();
            conn.execute(
                "UPDATE repositories SET name = ?2, description = ?3, provider = ?4, \
                 remote_id = ?5, owner = ?6, remote_url = ?7, visibility = ?8, \
                 default_branch = ?9, last_synced_at = ?10, updated_at = ?11 WHERE id = ?1",
                params![
                    id_text(repository.id),
                    repository.name.as_str(),
                    repository.description,
                    remote.map(|r| r.provider.as_str()),
                    remote.and_then(|r| r.remote_id.as_deref()),
                    remote.map(|r| r.owner.as_str()),
                    remote.and_then(|r| r.url.as_deref()),
                    remote.and_then(|r| r.visibility).map(Visibility::as_str),
                    remote.and_then(|r| r.default_branch.as_deref()),
                    remote
                        .and_then(|r| r.last_synced_at)
                        .map(Timestamp::unix_millis),
                    repository.updated_at.unix_millis(),
                ],
            )
        })?;
        require_change(changed, "repository")
    }

    fn get_repository(&self, id: RepositoryId) -> StoreResult<Option<Repository>> {
        self.with_connection(|conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM repositories WHERE id = ?1"),
                [id_text(id)],
                repository_from_row,
            )
            .optional()
        })
    }

    fn list_repositories(&self) -> StoreResult<Vec<Repository>> {
        self.with_connection(|conn| {
            let mut statement = conn.prepare_cached(&format!(
                "SELECT {COLUMNS} FROM repositories ORDER BY name COLLATE NOCASE, id"
            ))?;
            collect_rows(&mut statement, [], repository_from_row)
        })
    }

    fn find_repository_by_remote(
        &self,
        provider: Provider,
        owner: &str,
        name: &str,
    ) -> StoreResult<Option<Repository>> {
        self.with_connection(|conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS} FROM repositories \
                     WHERE provider = ?1 AND lower(owner) = lower(?2) AND lower(name) = lower(?3) \
                     ORDER BY created_at, id LIMIT 1"
                ),
                params![provider.as_str(), owner, name],
                repository_from_row,
            )
            .optional()
        })
    }

    fn delete_repository(&self, id: RepositoryId) -> StoreResult<()> {
        let changed = self.with_connection(|conn| {
            let tx = conn.transaction()?;
            // Clear the primary designation first: removing a linked
            // repository would otherwise violate the composite foreign key.
            tx.execute(
                "UPDATE projects SET primary_repository_id = NULL WHERE primary_repository_id = ?1",
                [id_text(id)],
            )?;
            // Links cascade; checkouts are detached by ON DELETE SET NULL.
            let changed = tx.execute("DELETE FROM repositories WHERE id = ?1", [id_text(id)])?;
            tx.commit()?;
            Ok(changed)
        })?;
        require_change(changed, "repository")
    }
}
