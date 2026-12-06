//! Persistence of journal entries.

use std::collections::HashMap;

use devledger_application::ports::{
    EntrySummary, JournalStore, MAX_NOTES_PER_COMMIT, StoreResult, TagCount,
};
use devledger_domain::journal::{
    BranchRef, CommitRef, EntryTitle, FollowUp, JournalEntry, JournalEntryId, Tag,
};
use devledger_domain::projects::ProjectId;
use devledger_domain::repositories::RepositoryId;
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension as _, Row, params};

use super::codec::{
    conversion_failure, id_text, opt_id_text, read_id, read_opt_id, read_timestamp,
};
use super::{SqliteStore, require_change};

const COLUMNS: &str = "id, title, body, project_id, repository_id, commit_id, branch, \
                       follow_up, created_at, updated_at";

/// The tags as one space-separated string, kept in `journal_entries.tags_text`
/// so the full-text index (migration 0008) can see them. Written together with
/// the entry, in the same statement, by this store only.
fn tags_text(entry: &JournalEntry) -> String {
    entry
        .tags
        .iter()
        .map(Tag::as_str)
        .collect::<Vec<_>>()
        .join(" ")
}

/// An entry without its tags (they live in another table).
fn entry_from_row(row: &Row<'_>) -> rusqlite::Result<JournalEntry> {
    let title: String = row.get(1)?;
    let commit: Option<String> = row.get(5)?;
    let branch: Option<String> = row.get(6)?;
    let follow_up: String = row.get(7)?;
    Ok(JournalEntry {
        id: read_id(row, 0)?,
        title: EntryTitle::new(&title).map_err(|e| conversion_failure(1, Type::Text, e))?,
        body: row.get(2)?,
        project: read_opt_id(row, 3)?,
        repository: read_opt_id(row, 4)?,
        commit: commit
            .as_deref()
            .map(CommitRef::new)
            .transpose()
            .map_err(|e| conversion_failure(5, Type::Text, e))?,
        branch: branch
            .as_deref()
            .map(BranchRef::new)
            .transpose()
            .map_err(|e| conversion_failure(6, Type::Text, e))?,
        tags: Vec::new(),
        follow_up: follow_up
            .parse::<FollowUp>()
            .map_err(|e| conversion_failure(7, Type::Text, e))?,
        created_at: read_timestamp(row, 8)?,
        updated_at: read_timestamp(row, 9)?,
    })
}

fn parse_tag(text: &str) -> rusqlite::Result<Tag> {
    Tag::new(text).map_err(|e| conversion_failure(0, Type::Text, e))
}

/// Tags of one entry, in the order they were written.
fn tags_of(conn: &Connection, id: &str) -> rusqlite::Result<Vec<Tag>> {
    let mut statement =
        conn.prepare_cached("SELECT tag FROM journal_tags WHERE entry_id = ?1 ORDER BY position")?;
    let rows = statement.query_map([id], |row| parse_tag(&row.get::<_, String>(0)?))?;
    rows.collect()
}

fn write_tags(conn: &Connection, entry: &JournalEntry) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM journal_tags WHERE entry_id = ?1",
        [id_text(entry.id)],
    )?;
    let mut insert = conn
        .prepare_cached("INSERT INTO journal_tags (entry_id, tag, position) VALUES (?1, ?2, ?3)")?;
    for (position, tag) in entry.tags.iter().enumerate() {
        insert.execute(params![id_text(entry.id), tag.as_str(), position])?;
    }
    Ok(())
}

/// Every entry with its tags, most recently changed first. Shared with the
/// export snapshot, which runs it inside a larger read transaction.
pub(super) fn list_all(conn: &Connection) -> rusqlite::Result<Vec<JournalEntry>> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM journal_entries ORDER BY updated_at DESC, id DESC"
    ))?;
    let mut entries = statement
        .query_map([], entry_from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    // One query for every tag, not one per entry.
    let mut by_entry: HashMap<String, Vec<Tag>> = HashMap::new();
    let mut tags =
        conn.prepare_cached("SELECT entry_id, tag FROM journal_tags ORDER BY entry_id, position")?;
    let rows = tags.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            parse_tag(&row.get::<_, String>(1)?)?,
        ))
    })?;
    for row in rows {
        let (entry_id, tag) = row?;
        by_entry.entry(entry_id).or_default().push(tag);
    }
    for entry in &mut entries {
        entry.tags = by_entry.remove(&id_text(entry.id)).unwrap_or_default();
    }
    Ok(entries)
}

impl JournalStore for SqliteStore {
    fn insert_entry(&self, entry: &JournalEntry) -> StoreResult<()> {
        self.with_connection(|conn| {
            // Dropping the transaction on error rolls everything back.
            let tx = conn.transaction()?;
            tx.execute(
                &format!(
                    "INSERT INTO journal_entries ({COLUMNS}, tags_text) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"
                ),
                params![
                    id_text(entry.id),
                    entry.title.as_str(),
                    entry.body,
                    opt_id_text(entry.project),
                    opt_id_text(entry.repository),
                    entry.commit.as_ref().map(CommitRef::as_str),
                    entry.branch.as_ref().map(BranchRef::as_str),
                    entry.follow_up.as_str(),
                    entry.created_at.unix_millis(),
                    entry.updated_at.unix_millis(),
                    tags_text(entry),
                ],
            )?;
            write_tags(&tx, entry)?;
            tx.commit()
        })
    }

    fn update_entry(&self, entry: &JournalEntry) -> StoreResult<()> {
        let changed = self.with_connection(|conn| {
            let tx = conn.transaction()?;
            let changed = tx.execute(
                "UPDATE journal_entries SET title = ?2, body = ?3, project_id = ?4, \
                 repository_id = ?5, commit_id = ?6, branch = ?7, follow_up = ?8, \
                 updated_at = ?9, tags_text = ?10 WHERE id = ?1",
                params![
                    id_text(entry.id),
                    entry.title.as_str(),
                    entry.body,
                    opt_id_text(entry.project),
                    opt_id_text(entry.repository),
                    entry.commit.as_ref().map(CommitRef::as_str),
                    entry.branch.as_ref().map(BranchRef::as_str),
                    entry.follow_up.as_str(),
                    entry.updated_at.unix_millis(),
                    tags_text(entry),
                ],
            )?;
            if changed > 0 {
                write_tags(&tx, entry)?;
            }
            tx.commit()?;
            Ok(changed)
        })?;
        require_change(changed, "journal entry")
    }

    fn delete_entry(&self, id: JournalEntryId) -> StoreResult<()> {
        let changed = self.with_connection(|conn| {
            conn.execute("DELETE FROM journal_entries WHERE id = ?1", [id_text(id)])
        })?;
        require_change(changed, "journal entry")
    }

    fn get_entry(&self, id: JournalEntryId) -> StoreResult<Option<JournalEntry>> {
        self.with_connection(|conn| {
            let found = conn
                .query_row(
                    &format!("SELECT {COLUMNS} FROM journal_entries WHERE id = ?1"),
                    [id_text(id)],
                    entry_from_row,
                )
                .optional()?;
            let Some(mut entry) = found else {
                return Ok(None);
            };
            entry.tags = tags_of(conn, &id_text(id))?;
            Ok(Some(entry))
        })
    }

    fn list_entries(&self) -> StoreResult<Vec<JournalEntry>> {
        self.with_connection(|conn| list_all(conn))
    }

    fn list_entries_for_commit(
        &self,
        commit: &str,
        repository: Option<RepositoryId>,
    ) -> StoreResult<Vec<EntrySummary>> {
        self.with_connection(|conn| {
            // The stored text is the start of the full hash. `substr` cuts the
            // hash to the stored length, so no user text is ever a pattern,
            // and a stored text longer than the hash cannot match.
            let mut statement = conn.prepare_cached(
                "SELECT id, title, follow_up, updated_at FROM journal_entries \
                 WHERE commit_id IS NOT NULL \
                   AND substr(?1, 1, length(commit_id)) = commit_id \
                   AND (repository_id IS NULL OR repository_id = ?2) \
                 ORDER BY updated_at DESC, id DESC LIMIT ?3",
            )?;
            let rows = statement.query_map(
                params![
                    commit.to_ascii_lowercase(),
                    opt_id_text(repository),
                    i64::try_from(MAX_NOTES_PER_COMMIT).unwrap_or(i64::MAX),
                ],
                entry_summary,
            )?;
            rows.collect()
        })
    }

    fn list_recent_entries(&self, limit: usize) -> StoreResult<Vec<EntrySummary>> {
        self.with_connection(|conn| {
            let mut statement = conn.prepare_cached(
                "SELECT id, title, follow_up, updated_at FROM journal_entries \
                 ORDER BY updated_at DESC, id DESC LIMIT ?1",
            )?;
            let rows = statement.query_map([sql_limit(limit)], entry_summary)?;
            rows.collect()
        })
    }

    fn list_open_follow_ups(&self, limit: usize) -> StoreResult<Vec<EntrySummary>> {
        self.with_connection(|conn| {
            let mut statement = conn.prepare_cached(
                "SELECT id, title, follow_up, updated_at FROM journal_entries \
                 WHERE follow_up = 'open' \
                 ORDER BY updated_at DESC, id DESC LIMIT ?1",
            )?;
            let rows = statement.query_map([sql_limit(limit)], entry_summary)?;
            rows.collect()
        })
    }

    fn list_recent_entries_in_project(
        &self,
        project: ProjectId,
        limit: usize,
    ) -> StoreResult<Vec<EntrySummary>> {
        self.in_project(project, limit, false)
    }

    fn list_open_follow_ups_in_project(
        &self,
        project: ProjectId,
        limit: usize,
    ) -> StoreResult<Vec<EntrySummary>> {
        self.in_project(project, limit, true)
    }

    fn list_tags(&self) -> StoreResult<Vec<TagCount>> {
        self.with_connection(|conn| {
            let mut statement = conn.prepare_cached(
                "SELECT tag, COUNT(*) FROM journal_tags GROUP BY tag \
                 ORDER BY COUNT(*) DESC, tag",
            )?;
            let rows = statement.query_map([], |row| {
                Ok(TagCount {
                    tag: parse_tag(&row.get::<_, String>(0)?)?,
                    entries: row.get(1)?,
                })
            })?;
            rows.collect()
        })
    }
}

impl SqliteStore {
    /// Entries that name `project`, or a repository linked to it; only the
    /// open follow-ups when `only_open`. Bodies are never read.
    fn in_project(
        &self,
        project: ProjectId,
        limit: usize,
        only_open: bool,
    ) -> StoreResult<Vec<EntrySummary>> {
        self.with_connection(|conn| {
            let mut statement = conn.prepare_cached(
                "SELECT id, title, follow_up, updated_at FROM journal_entries \
                 WHERE (project_id = ?1 \
                        OR repository_id IN \
                           (SELECT repository_id FROM project_repositories WHERE project_id = ?1)) \
                   AND (?2 = 0 OR follow_up = 'open') \
                 ORDER BY updated_at DESC, id DESC LIMIT ?3",
            )?;
            let rows = statement.query_map(
                params![id_text(project), i64::from(only_open), sql_limit(limit)],
                entry_summary,
            )?;
            rows.collect()
        })
    }
}

/// Reads the four columns every [`EntrySummary`] query selects, in order:
/// id, title, follow-up, last change.
fn entry_summary(row: &Row<'_>) -> rusqlite::Result<EntrySummary> {
    let title: String = row.get(1)?;
    let follow_up: String = row.get(2)?;
    Ok(EntrySummary {
        id: read_id(row, 0)?,
        title: EntryTitle::new(&title).map_err(|e| conversion_failure(1, Type::Text, e))?,
        follow_up: follow_up
            .parse::<FollowUp>()
            .map_err(|e| conversion_failure(2, Type::Text, e))?,
        updated_at: read_timestamp(row, 3)?,
    })
}

/// A caller's row limit as SQLite's signed integer.
fn sql_limit(limit: usize) -> i64 {
    i64::try_from(limit).unwrap_or(i64::MAX)
}
