//! Persistence of architectural decision records.

use std::collections::HashMap;

use devledger_application::ports::{
    DecisionStore, DecisionSummary, RecentDecision, StoreError, StoreResult,
};
use devledger_domain::decisions::{
    Decision, DecisionId, DecisionNumber, DecisionStatus, DecisionTitle,
};
use devledger_domain::journal::JournalEntryId;
use devledger_domain::projects::ProjectId;
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension as _, Row, params};

use super::codec::{
    conversion_failure, id_text, opt_id_text, read_id, read_opt_id, read_timestamp,
};
use super::{SqliteStore, require_change};

const COLUMNS: &str = "id, project_id, number, title, context, decision, rationale, \
                       alternatives, consequences, status, repository_id, superseded_by, \
                       created_at, updated_at";

/// A decision without its journal links (they live in another table).
fn decision_from_row(row: &Row<'_>) -> rusqlite::Result<Decision> {
    let number: i64 = row.get(2)?;
    let title: String = row.get(3)?;
    let status: String = row.get(9)?;
    Ok(Decision {
        id: read_id(row, 0)?,
        project: read_id(row, 1)?,
        number: u32::try_from(number)
            .ok()
            .and_then(DecisionNumber::new)
            .ok_or(rusqlite::Error::IntegralValueOutOfRange(2, number))?,
        title: DecisionTitle::new(&title).map_err(|e| conversion_failure(3, Type::Text, e))?,
        context: row.get(4)?,
        decision: row.get(5)?,
        rationale: row.get(6)?,
        alternatives: row.get(7)?,
        consequences: row.get(8)?,
        status: status
            .parse::<DecisionStatus>()
            .map_err(|e| conversion_failure(9, Type::Text, e))?,
        repository: read_opt_id(row, 10)?,
        superseded_by: read_opt_id(row, 11)?,
        related_entries: Vec::new(),
        created_at: read_timestamp(row, 12)?,
        updated_at: read_timestamp(row, 13)?,
    })
}

fn parse_entry_id(text: &str) -> rusqlite::Result<JournalEntryId> {
    text.parse()
        .map_err(|e| conversion_failure(0, Type::Text, e))
}

/// Linked journal entries of one decision, in the order they were chosen.
fn links_of(conn: &Connection, id: &str) -> rusqlite::Result<Vec<JournalEntryId>> {
    let mut statement = conn.prepare_cached(
        "SELECT entry_id FROM decision_journal_links WHERE decision_id = ?1 ORDER BY position",
    )?;
    let rows = statement.query_map([id], |row| parse_entry_id(&row.get::<_, String>(0)?))?;
    rows.collect()
}

fn write_links(conn: &Connection, decision: &Decision) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM decision_journal_links WHERE decision_id = ?1",
        [id_text(decision.id)],
    )?;
    let mut insert = conn.prepare_cached(
        "INSERT INTO decision_journal_links (decision_id, entry_id, position) \
         VALUES (?1, ?2, ?3)",
    )?;
    for (position, entry) in decision.related_entries.iter().enumerate() {
        insert.execute(params![id_text(decision.id), id_text(*entry), position])?;
    }
    Ok(())
}

fn last_number(conn: &Connection, project: &str) -> rusqlite::Result<i64> {
    Ok(conn
        .query_row(
            "SELECT last_number FROM decision_counters WHERE project_id = ?1",
            [project],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(0))
}

/// Every decision with its journal links, most recently changed first.
/// Shared with the export snapshot, which runs it inside a larger read
/// transaction.
pub(super) fn list_all(conn: &Connection) -> rusqlite::Result<Vec<Decision>> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM architectural_decisions \
         ORDER BY updated_at DESC, id DESC"
    ))?;
    let mut decisions = statement
        .query_map([], decision_from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    // One query for every link, not one per decision.
    let mut by_decision: HashMap<String, Vec<JournalEntryId>> = HashMap::new();
    let mut links = conn.prepare_cached(
        "SELECT decision_id, entry_id FROM decision_journal_links \
         ORDER BY decision_id, position",
    )?;
    let rows = links.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            parse_entry_id(&row.get::<_, String>(1)?)?,
        ))
    })?;
    for row in rows {
        let (decision_id, entry) = row?;
        by_decision.entry(decision_id).or_default().push(entry);
    }
    for decision in &mut decisions {
        decision.related_entries = by_decision
            .remove(&id_text(decision.id))
            .unwrap_or_default();
    }
    Ok(decisions)
}

impl DecisionStore for SqliteStore {
    fn next_decision_number(&self, project: ProjectId) -> StoreResult<DecisionNumber> {
        let used = self.with_connection(|conn| last_number(conn, &id_text(project)))?;
        u32::try_from(used + 1)
            .ok()
            .and_then(DecisionNumber::new)
            .ok_or(StoreError::Conflict {
                reason: "the project has no decision numbers left",
            })
    }

    fn insert_decision(&self, decision: &Decision) -> StoreResult<()> {
        // The inner result carries "the number was taken", which is not a
        // database failure.
        self.with_connection(|conn| {
            // Dropping the transaction on any early return rolls it back.
            let tx = conn.transaction()?;
            let project = id_text(decision.project);
            let number = i64::from(decision.number.get());
            if last_number(&tx, &project)? + 1 != number {
                return Ok(Err(StoreError::Conflict {
                    reason: "the decision number is no longer the next one",
                }));
            }
            tx.execute(
                &format!(
                    "INSERT INTO architectural_decisions ({COLUMNS}) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)"
                ),
                params![
                    id_text(decision.id),
                    project,
                    number,
                    decision.title.as_str(),
                    decision.context,
                    decision.decision,
                    decision.rationale,
                    decision.alternatives,
                    decision.consequences,
                    decision.status.as_str(),
                    opt_id_text(decision.repository),
                    opt_id_text(decision.superseded_by),
                    decision.created_at.unix_millis(),
                    decision.updated_at.unix_millis(),
                ],
            )?;
            tx.execute(
                "INSERT INTO decision_counters (project_id, last_number) VALUES (?1, ?2) \
                 ON CONFLICT (project_id) DO UPDATE SET last_number = excluded.last_number",
                params![project, number],
            )?;
            write_links(&tx, decision)?;
            tx.commit()?;
            Ok(Ok(()))
        })?
    }

    fn update_decision(&self, decision: &Decision) -> StoreResult<()> {
        // The number and project are deliberately not in this statement.
        let changed = self.with_connection(|conn| {
            let tx = conn.transaction()?;
            let changed = tx.execute(
                "UPDATE architectural_decisions SET title = ?2, context = ?3, decision = ?4, \
                 rationale = ?5, alternatives = ?6, consequences = ?7, status = ?8, \
                 repository_id = ?9, superseded_by = ?10, updated_at = ?11 WHERE id = ?1",
                params![
                    id_text(decision.id),
                    decision.title.as_str(),
                    decision.context,
                    decision.decision,
                    decision.rationale,
                    decision.alternatives,
                    decision.consequences,
                    decision.status.as_str(),
                    opt_id_text(decision.repository),
                    opt_id_text(decision.superseded_by),
                    decision.updated_at.unix_millis(),
                ],
            )?;
            if changed > 0 {
                write_links(&tx, decision)?;
            }
            tx.commit()?;
            Ok(changed)
        })?;
        require_change(changed, "decision")
    }

    fn delete_decision(&self, id: DecisionId) -> StoreResult<()> {
        let changed = self.with_connection(|conn| {
            conn.execute(
                "DELETE FROM architectural_decisions WHERE id = ?1",
                [id_text(id)],
            )
        })?;
        require_change(changed, "decision")
    }

    fn get_decision(&self, id: DecisionId) -> StoreResult<Option<Decision>> {
        self.with_connection(|conn| {
            let found = conn
                .query_row(
                    &format!("SELECT {COLUMNS} FROM architectural_decisions WHERE id = ?1"),
                    [id_text(id)],
                    decision_from_row,
                )
                .optional()?;
            let Some(mut decision) = found else {
                return Ok(None);
            };
            decision.related_entries = links_of(conn, &id_text(id))?;
            Ok(Some(decision))
        })
    }

    fn list_decisions(&self) -> StoreResult<Vec<Decision>> {
        self.with_connection(|conn| list_all(conn))
    }

    fn list_decisions_linking(&self, entry: JournalEntryId) -> StoreResult<Vec<DecisionSummary>> {
        self.with_connection(|conn| {
            let mut statement = conn.prepare_cached(
                "SELECT d.id, d.project_id, d.number, d.title, d.status \
                 FROM architectural_decisions d \
                 JOIN decision_journal_links l ON l.decision_id = d.id \
                 WHERE l.entry_id = ?1 \
                 ORDER BY d.updated_at DESC, d.id DESC",
            )?;
            let rows = statement.query_map([id_text(entry)], |row| {
                let number: i64 = row.get(2)?;
                let title: String = row.get(3)?;
                let status: String = row.get(4)?;
                Ok(DecisionSummary {
                    id: read_id(row, 0)?,
                    project: read_id(row, 1)?,
                    number: u32::try_from(number)
                        .ok()
                        .and_then(DecisionNumber::new)
                        .ok_or(rusqlite::Error::IntegralValueOutOfRange(2, number))?,
                    title: DecisionTitle::new(&title)
                        .map_err(|e| conversion_failure(3, Type::Text, e))?,
                    status: status
                        .parse::<DecisionStatus>()
                        .map_err(|e| conversion_failure(4, Type::Text, e))?,
                })
            })?;
            rows.collect()
        })
    }

    fn list_recent_decisions(&self, limit: usize) -> StoreResult<Vec<RecentDecision>> {
        self.recent_decisions(None, limit)
    }

    fn list_recent_decisions_in_project(
        &self,
        project: ProjectId,
        limit: usize,
    ) -> StoreResult<Vec<RecentDecision>> {
        self.recent_decisions(Some(project), limit)
    }
}

impl SqliteStore {
    /// The newest decisions, of one project when `project` is given.
    fn recent_decisions(
        &self,
        project: Option<ProjectId>,
        limit: usize,
    ) -> StoreResult<Vec<RecentDecision>> {
        self.with_connection(|conn| {
            let mut statement = conn.prepare_cached(
                "SELECT id, project_id, number, title, status, updated_at \
                 FROM architectural_decisions \
                 WHERE (?1 IS NULL OR project_id = ?1) \
                 ORDER BY updated_at DESC, id DESC LIMIT ?2",
            )?;
            let rows = statement.query_map(
                params![
                    opt_id_text(project),
                    i64::try_from(limit).unwrap_or(i64::MAX)
                ],
                |row| {
                    let number: i64 = row.get(2)?;
                    let title: String = row.get(3)?;
                    let status: String = row.get(4)?;
                    Ok(RecentDecision {
                        summary: DecisionSummary {
                            id: read_id(row, 0)?,
                            project: read_id(row, 1)?,
                            number: u32::try_from(number)
                                .ok()
                                .and_then(DecisionNumber::new)
                                .ok_or(rusqlite::Error::IntegralValueOutOfRange(2, number))?,
                            title: DecisionTitle::new(&title)
                                .map_err(|e| conversion_failure(3, Type::Text, e))?,
                            status: status
                                .parse::<DecisionStatus>()
                                .map_err(|e| conversion_failure(4, Type::Text, e))?,
                        },
                        updated_at: read_timestamp(row, 5)?,
                    })
                },
            )?;
            rows.collect()
        })
    }
}
