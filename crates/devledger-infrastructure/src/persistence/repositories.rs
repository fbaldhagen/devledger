use devledger_application::ports::{RepositoryStore, StoreResult};
use devledger_domain::common::Timestamp;
use devledger_domain::repositories::{
    OwnerKind, Provider, RemoteDetails, RemoteRepository, Repository, RepositoryId, RepositoryName,
    Visibility,
};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension as _, Row, named_params, params};

use super::codec::{
    collect_rows, conversion_failure, id_text, read_id, read_opt_parsed, read_opt_timestamp,
    read_timestamp,
};
use super::{SqliteStore, require_change};

const COLUMNS: &str = "id, name, description, provider, remote_id, owner, remote_url, \
                       visibility, default_branch, last_synced_at, created_at, updated_at, \
                       remote_description, remote_language, remote_is_fork, remote_is_archived, \
                       remote_pushed_at, remote_owner_kind, remote_owner_id, pinned_at";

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
                details: details_from_row(row)?,
            })
        }
    };

    Ok(Repository {
        id: read_id(row, 0)?,
        name: RepositoryName::new(&name).map_err(|e| conversion_failure(1, Type::Text, e))?,
        description: row.get(2)?,
        remote,
        pinned_at: read_opt_timestamp(row, 19)?,
        created_at: read_timestamp(row, 10)?,
        updated_at: read_timestamp(row, 11)?,
    })
}

/// Provider facts exist only once a synchronisation stored the owner's kind
/// and id; a row without them is known only from a remote URL.
fn details_from_row(row: &Row<'_>) -> rusqlite::Result<Option<RemoteDetails>> {
    let owner_kind: Option<OwnerKind> = read_opt_parsed(row, 17)?;
    let owner_id: Option<i64> = row.get(18)?;
    let (Some(owner_kind), Some(owner_id)) = (owner_kind, owner_id) else {
        return Ok(None);
    };
    Ok(Some(RemoteDetails {
        description: row.get(12)?,
        language: row.get(13)?,
        is_fork: row.get::<_, Option<bool>>(14)?.unwrap_or(false),
        is_archived: row.get::<_, Option<bool>>(15)?.unwrap_or(false),
        pushed_at: read_opt_timestamp(row, 16)?,
        owner_kind,
        owner_id: u64::try_from(owner_id).map_err(|e| conversion_failure(18, Type::Integer, e))?,
    }))
}

/// Writes every column, for an insert or an update by `id`.
fn write(conn: &Connection, sql: &str, repository: &Repository) -> rusqlite::Result<usize> {
    let remote = repository.remote.as_ref();
    let details = remote.and_then(|r| r.details.as_ref());
    let owner_id = details
        .map(|d| i64::try_from(d.owner_id))
        .transpose()
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    conn.execute(
        sql,
        named_params! {
            ":id": id_text(repository.id),
            ":name": repository.name.as_str(),
            ":description": repository.description,
            ":provider": remote.map(|r| r.provider.as_str()),
            ":remote_id": remote.and_then(|r| r.remote_id.as_deref()),
            ":owner": remote.map(|r| r.owner.as_str()),
            ":remote_url": remote.and_then(|r| r.url.as_deref()),
            ":visibility": remote.and_then(|r| r.visibility).map(Visibility::as_str),
            ":default_branch": remote.and_then(|r| r.default_branch.as_deref()),
            ":last_synced_at": remote
                .and_then(|r| r.last_synced_at)
                .map(Timestamp::unix_millis),
            ":created_at": repository.created_at.unix_millis(),
            ":updated_at": repository.updated_at.unix_millis(),
            ":remote_description": details.and_then(|d| d.description.as_deref()),
            ":remote_language": details.and_then(|d| d.language.as_deref()),
            ":remote_is_fork": details.map(|d| d.is_fork),
            ":remote_is_archived": details.map(|d| d.is_archived),
            ":remote_pushed_at": details
                .and_then(|d| d.pushed_at)
                .map(Timestamp::unix_millis),
            ":remote_owner_kind": details.map(|d| d.owner_kind.as_str()),
            ":remote_owner_id": owner_id,
        },
    )
}

/// Inserts a repository; shared with transactional callers.
/// Every repository ordered by name. Shared with the export snapshot, which
/// runs it inside a larger read transaction.
pub(super) fn list_all(conn: &Connection) -> rusqlite::Result<Vec<Repository>> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM repositories ORDER BY name COLLATE NOCASE, id"
    ))?;
    collect_rows(&mut statement, [], repository_from_row)
}

pub(super) fn insert(conn: &Connection, repository: &Repository) -> rusqlite::Result<usize> {
    write(
        conn,
        "INSERT INTO repositories (id, name, description, provider, remote_id, owner, \
         remote_url, visibility, default_branch, last_synced_at, created_at, updated_at, \
         remote_description, remote_language, remote_is_fork, remote_is_archived, \
         remote_pushed_at, remote_owner_kind, remote_owner_id) \
         VALUES (:id, :name, :description, :provider, :remote_id, :owner, :remote_url, \
         :visibility, :default_branch, :last_synced_at, :created_at, :updated_at, \
         :remote_description, :remote_language, :remote_is_fork, :remote_is_archived, \
         :remote_pushed_at, :remote_owner_kind, :remote_owner_id)",
        repository,
    )
}

/// Writes the whole record of an existing repository (by id); shared with
/// transactional callers.
pub(super) fn update(conn: &Connection, repository: &Repository) -> rusqlite::Result<usize> {
    write(
        conn,
        "UPDATE repositories SET name = :name, description = :description, \
         provider = :provider, remote_id = :remote_id, owner = :owner, \
         remote_url = :remote_url, visibility = :visibility, \
         default_branch = :default_branch, last_synced_at = :last_synced_at, \
         created_at = :created_at, updated_at = :updated_at, remote_description = :remote_description, \
         remote_language = :remote_language, remote_is_fork = :remote_is_fork, \
         remote_is_archived = :remote_is_archived, remote_pushed_at = :remote_pushed_at, \
         remote_owner_kind = :remote_owner_kind, remote_owner_id = :remote_owner_id \
         WHERE id = :id",
        repository,
    )
}

impl RepositoryStore for SqliteStore {
    fn insert_repository(&self, repository: &Repository) -> StoreResult<()> {
        self.with_connection(|conn| insert(conn, repository).map(|_| ()))
    }

    fn update_repository(&self, repository: &Repository) -> StoreResult<()> {
        let changed = self.with_connection(|conn| update(conn, repository))?;
        require_change(changed, "repository")
    }

    fn set_repository_pinned(
        &self,
        id: RepositoryId,
        pinned_at: Option<Timestamp>,
    ) -> StoreResult<()> {
        let changed = self.with_connection(|conn| {
            conn.execute(
                "UPDATE repositories SET pinned_at = ?2 WHERE id = ?1",
                params![id_text(id), pinned_at.map(Timestamp::unix_millis)],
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
        self.with_connection(|conn| list_all(conn))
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
