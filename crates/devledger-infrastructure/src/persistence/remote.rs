//! Persistence of the remote inventory: the listing-page cache and the
//! synchronisation state.

use devledger_application::ports::{
    ListingPage, ListingUpdate, RemoteInventoryStore, RemoteRepositoryInfo, RemoteSyncState,
    StoreResult, SyncFailure, SyncOutcome,
};
use devledger_domain::common::Timestamp;
use devledger_domain::repositories::{OwnerKind, Provider, RepositoryName, Visibility};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

use super::codec::{conversion_failure, read_opt_timestamp};
use super::{SqliteStore, repositories};

/// A repository as kept in the page cache. A private mirror of
/// [`RemoteRepositoryInfo`] so that stored text never depends on the shape of
/// an application type, and no serialisation leaks into other layers.
#[derive(Serialize, Deserialize)]
struct StoredRepository {
    id: String,
    owner: String,
    owner_id: u64,
    owner_kind: String,
    name: String,
    description: Option<String>,
    url: Option<String>,
    visibility: String,
    default_branch: Option<String>,
    language: Option<String>,
    fork: bool,
    archived: bool,
    pushed_at: Option<i64>,
}

impl StoredRepository {
    fn from_info(info: &RemoteRepositoryInfo) -> Self {
        Self {
            id: info.remote_id.clone(),
            owner: info.owner.clone(),
            owner_id: info.owner_id,
            owner_kind: info.owner_kind.as_str().to_owned(),
            name: info.name.to_string(),
            description: info.description.clone(),
            url: info.url.clone(),
            visibility: info.visibility.as_str().to_owned(),
            default_branch: info.default_branch.clone(),
            language: info.language.clone(),
            fork: info.is_fork,
            archived: info.is_archived,
            pushed_at: info.pushed_at.map(Timestamp::unix_millis),
        }
    }

    /// `None` when the stored text no longer makes sense.
    fn into_info(self) -> Option<RemoteRepositoryInfo> {
        Some(RemoteRepositoryInfo {
            remote_id: self.id,
            owner: self.owner,
            owner_id: self.owner_id,
            owner_kind: self.owner_kind.parse::<OwnerKind>().ok()?,
            name: RepositoryName::new(&self.name).ok()?,
            description: self.description,
            url: self.url,
            visibility: self.visibility.parse::<Visibility>().ok()?,
            default_branch: self.default_branch,
            language: self.language,
            is_fork: self.fork,
            is_archived: self.archived,
            pushed_at: self.pushed_at.map(Timestamp::from_unix_millis),
        })
    }
}

fn pages_json(page: &ListingPage) -> String {
    let stored: Vec<StoredRepository> = page
        .repositories
        .iter()
        .map(StoredRepository::from_info)
        .collect();
    // Plain strings and numbers always serialise.
    serde_json::to_string(&stored).unwrap_or_else(|_| "[]".to_owned())
}

fn account_id_to_sql(account_id: u64) -> rusqlite::Result<i64> {
    i64::try_from(account_id).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

fn read_state(conn: &Connection, provider: Provider) -> rusqlite::Result<RemoteSyncState> {
    let found = conn
        .query_row(
            "SELECT account_id, last_attempt_at, last_success_at, last_complete_at, outcome, \
             failure, retry_not_before, repositories_seen, skipped \
             FROM remote_sync_state WHERE provider = ?1",
            [provider.as_str()],
            |row| {
                let outcome: String = row.get(4)?;
                let failure: Option<String> = row.get(5)?;
                let account_id: Option<i64> = row.get(0)?;
                Ok(RemoteSyncState {
                    provider,
                    account_id: account_id.and_then(|id| u64::try_from(id).ok()),
                    last_attempt_at: read_opt_timestamp(row, 1)?,
                    last_success_at: read_opt_timestamp(row, 2)?,
                    last_complete_at: read_opt_timestamp(row, 3)?,
                    outcome: SyncOutcome::parse(&outcome).ok_or_else(|| {
                        conversion_failure(
                            4,
                            Type::Text,
                            std::io::Error::other("unknown synchronisation outcome"),
                        )
                    })?,
                    // An unfamiliar code (written by a newer version) is
                    // shown as no particular reason rather than refused.
                    failure: failure.as_deref().and_then(SyncFailure::parse),
                    retry_not_before: read_opt_timestamp(row, 6)?,
                    repositories_seen: row.get(7)?,
                    skipped: row.get(8)?,
                })
            },
        )
        .optional()?;
    Ok(found.unwrap_or_else(|| RemoteSyncState::never(provider)))
}

fn write_state(conn: &Connection, state: &RemoteSyncState) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO remote_sync_state (provider, account_id, last_attempt_at, last_success_at, \
         last_complete_at, outcome, failure, retry_not_before, repositories_seen, skipped) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
         ON CONFLICT (provider) DO UPDATE SET \
         account_id = excluded.account_id, last_attempt_at = excluded.last_attempt_at, \
         last_success_at = excluded.last_success_at, last_complete_at = excluded.last_complete_at, \
         outcome = excluded.outcome, failure = excluded.failure, \
         retry_not_before = excluded.retry_not_before, \
         repositories_seen = excluded.repositories_seen, skipped = excluded.skipped",
        params![
            state.provider.as_str(),
            state.account_id.map(account_id_to_sql).transpose()?,
            state.last_attempt_at.map(Timestamp::unix_millis),
            state.last_success_at.map(Timestamp::unix_millis),
            state.last_complete_at.map(Timestamp::unix_millis),
            state.outcome.as_str(),
            state.failure.map(SyncFailure::code),
            state.retry_not_before.map(Timestamp::unix_millis),
            state.repositories_seen,
            state.skipped,
        ],
    )?;
    Ok(())
}

impl RemoteInventoryStore for SqliteStore {
    fn load_sync_state(&self, provider: Provider) -> StoreResult<RemoteSyncState> {
        self.with_connection(|conn| read_state(conn, provider))
    }

    fn load_listing_pages(
        &self,
        provider: Provider,
        account_id: u64,
    ) -> StoreResult<Vec<ListingPage>> {
        self.with_connection(|conn| {
            // Pages belong to the account they were read for.
            if read_state(conn, provider)?.account_id != Some(account_id) {
                return Ok(Vec::new());
            }
            let mut statement = conn.prepare_cached(
                "SELECT url, etag, next_url, skipped, repositories \
                 FROM remote_listing_pages WHERE provider = ?1 ORDER BY position",
            )?;
            let rows = statement.query_map([provider.as_str()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, usize>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })?;
            let mut pages = Vec::new();
            for row in rows {
                let (url, etag, next, skipped, json) = row?;
                let stored: Option<Vec<StoredRepository>> = serde_json::from_str(&json).ok();
                let repositories: Option<Vec<RemoteRepositoryInfo>> = stored
                    .and_then(|list| list.into_iter().map(StoredRepository::into_info).collect());
                let Some(repositories) = repositories else {
                    // A cache that cannot be read is no cache: everything is
                    // downloaded again, which is always correct.
                    tracing::debug!("discarding unreadable listing cache");
                    return Ok(Vec::new());
                };
                pages.push(ListingPage {
                    url,
                    etag,
                    next,
                    repositories,
                    skipped,
                    revalidated: false,
                });
            }
            Ok(pages)
        })
    }

    fn apply_listing(&self, update: &ListingUpdate) -> StoreResult<()> {
        self.with_connection(|conn| {
            // Dropping the transaction on error rolls everything back.
            let tx = conn.transaction()?;
            for repository in &update.insert {
                repositories::insert(&tx, repository)?;
            }
            for repository in &update.update {
                if repositories::update(&tx, repository)? == 0 {
                    return Err(rusqlite::Error::QueryReturnedNoRows);
                }
            }
            tx.execute(
                "DELETE FROM remote_listing_pages WHERE provider = ?1",
                [update.provider.as_str()],
            )?;
            for (position, page) in update.pages.iter().enumerate() {
                tx.execute(
                    "INSERT INTO remote_listing_pages \
                     (provider, position, url, etag, next_url, skipped, repositories) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        update.provider.as_str(),
                        position,
                        page.url,
                        page.etag,
                        page.next,
                        page.skipped,
                        pages_json(page),
                    ],
                )?;
            }
            write_state(&tx, &update.state)?;
            tx.commit()
        })
    }

    fn save_sync_state(&self, state: &RemoteSyncState) -> StoreResult<()> {
        self.with_connection(|conn| write_state(conn, state))
    }

    fn clear_listing_cache(&self, provider: Provider) -> StoreResult<()> {
        self.with_connection(|conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "DELETE FROM remote_listing_pages WHERE provider = ?1",
                [provider.as_str()],
            )?;
            tx.execute(
                "UPDATE remote_sync_state SET account_id = NULL WHERE provider = ?1",
                [provider.as_str()],
            )?;
            tx.commit()
        })
    }
}
