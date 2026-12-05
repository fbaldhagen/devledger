//! Full-text search over the FTS5 indexes created by migration 0008.

use devledger_application::ports::{SearchHit, SearchKind, SearchStore, SearchTarget, StoreResult};
use devledger_application::search::SearchQuery;
use devledger_domain::projects::ProjectId;
use rusqlite::Row;

use super::SqliteStore;
use super::codec::{read_id, read_opt_id};

/// One query per kind. All return the same seven columns:
/// id, title, label, snippet, project id, journal entry id, decision id.
/// `?1` is the match expression, `?2` the limit. Titles weigh most.
const QUERIES: [(SearchKind, &str); 5] = [
    (
        SearchKind::Project,
        "SELECT p.id, p.name, CASE WHEN p.archived_at IS NOT NULL THEN 'Archived' END, \
                snippet(search_projects, -1, '', '', '…', 12), NULL, NULL, NULL \
         FROM search_projects JOIN projects p ON p.rowid = search_projects.rowid \
         WHERE search_projects MATCH ?1 \
         ORDER BY bm25(search_projects, 10.0, 1.0), p.id LIMIT ?2",
    ),
    (
        SearchKind::Repository,
        "SELECT r.id, r.name, r.owner, \
                snippet(search_repositories, -1, '', '', '…', 12), NULL, NULL, NULL \
         FROM search_repositories JOIN repositories r ON r.rowid = search_repositories.rowid \
         WHERE search_repositories MATCH ?1 \
         ORDER BY bm25(search_repositories, 10.0, 4.0, 2.0, 2.0, 3.0), r.id LIMIT ?2",
    ),
    (
        SearchKind::JournalEntry,
        "SELECT j.id, j.title, NULL, \
                snippet(search_journal, -1, '', '', '…', 12), j.project_id, NULL, NULL \
         FROM search_journal JOIN journal_entries j ON j.rowid = search_journal.rowid \
         WHERE search_journal MATCH ?1 \
         ORDER BY bm25(search_journal, 10.0, 1.0, 6.0), j.id LIMIT ?2",
    ),
    (
        SearchKind::Decision,
        "SELECT d.id, d.title, 'ADR ' || d.number, \
                snippet(search_decisions, -1, '', '', '…', 12), d.project_id, NULL, NULL \
         FROM search_decisions JOIN architectural_decisions d ON d.rowid = search_decisions.rowid \
         WHERE search_decisions MATCH ?1 \
         ORDER BY bm25(search_decisions, 10.0, 2.0, 4.0, 2.0, 1.0, 1.0), d.id LIMIT ?2",
    ),
    (
        SearchKind::NextAction,
        "SELECT a.id, a.title, CASE WHEN a.completed_at IS NOT NULL THEN 'Done' END, \
                snippet(search_actions, -1, '', '', '…', 12), \
                a.project_id, a.journal_entry_id, a.decision_id, a.repository_id \
         FROM search_actions JOIN next_actions a ON a.rowid = search_actions.rowid \
         WHERE search_actions MATCH ?1 \
         ORDER BY bm25(search_actions, 10.0, 1.0), a.id LIMIT ?2",
    ),
];

/// The terms as an FTS5 expression: each is a quoted phrase matched as a
/// word prefix, and all must match. Quoting means no input can act as an
/// FTS5 operator, column filter or syntax.
fn match_expression(query: &SearchQuery) -> String {
    query
        .terms()
        .iter()
        .map(|term| format!("\"{}\"*", term.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" ")
}

/// One line, single spaces. The snippet is dropped when it only repeats the
/// title (the words occur nowhere else).
fn tidy_snippet(snippet: &str, title: &str) -> String {
    let line = snippet.split_whitespace().collect::<Vec<_>>().join(" ");
    let plain = line.trim_matches('…').trim();
    if plain.is_empty() || plain == title.trim() {
        String::new()
    } else {
        line
    }
}

fn hit_from_row(kind: SearchKind, row: &Row<'_>) -> rusqlite::Result<SearchHit> {
    let title: String = row.get(1)?;
    let snippet = tidy_snippet(&row.get::<_, String>(3)?, &title);
    let project: Option<ProjectId> = read_opt_id(row, 4)?;
    let open = match kind {
        SearchKind::Project => Some(SearchTarget::Project(read_id(row, 0)?)),
        SearchKind::Repository => Some(SearchTarget::Repository(read_id(row, 0)?)),
        SearchKind::JournalEntry => Some(SearchTarget::JournalEntry(read_id(row, 0)?)),
        SearchKind::Decision => Some(SearchTarget::Decision(read_id(row, 0)?)),
        // An action opens the most specific thing it is attached to.
        SearchKind::NextAction => {
            let entry = read_opt_id(row, 5)?;
            let decision = read_opt_id(row, 6)?;
            let repository = read_opt_id(row, 7)?;
            decision
                .map(SearchTarget::Decision)
                .or(entry.map(SearchTarget::JournalEntry))
                .or(project.map(SearchTarget::Project))
                .or(repository.map(SearchTarget::Repository))
        }
    };
    Ok(SearchHit {
        kind,
        open,
        title,
        label: row.get(2)?,
        snippet,
        project,
    })
}

/// FTS5 reports a malformed expression as a plain SQL error. Quoting makes
/// that practically impossible, but a search that cannot be understood
/// should find nothing rather than fail.
fn is_fts_syntax_error(error: &rusqlite::Error) -> bool {
    matches!(error, rusqlite::Error::SqliteFailure(_, Some(message)) if message.starts_with("fts5"))
}

impl SearchStore for SqliteStore {
    fn search(&self, query: &SearchQuery, limit_per_kind: usize) -> StoreResult<Vec<SearchHit>> {
        let expression = match_expression(query);
        let limit = i64::try_from(limit_per_kind).unwrap_or(i64::MAX);
        self.with_connection(|conn| {
            let mut hits = Vec::new();
            for (kind, sql) in QUERIES {
                let mut statement = conn.prepare_cached(sql)?;
                let rows = statement.query_map(rusqlite::params![expression, limit], |row| {
                    hit_from_row(kind, row)
                });
                let found: rusqlite::Result<Vec<SearchHit>> = match rows {
                    Ok(rows) => rows.collect(),
                    Err(error) => Err(error),
                };
                match found {
                    Ok(found) => hits.extend(found),
                    Err(error) if is_fts_syntax_error(&error) => {}
                    Err(error) => return Err(error),
                }
            }
            Ok(hits)
        })
    }

    fn rebuild_index(&self) -> StoreResult<()> {
        self.with_connection(|conn| {
            conn.execute_batch(
                "INSERT INTO search_projects (search_projects) VALUES ('rebuild'); \
                 INSERT INTO search_repositories (search_repositories) VALUES ('rebuild'); \
                 INSERT INTO search_journal (search_journal) VALUES ('rebuild'); \
                 INSERT INTO search_decisions (search_decisions) VALUES ('rebuild'); \
                 INSERT INTO search_actions (search_actions) VALUES ('rebuild');",
            )
        })
    }
}
