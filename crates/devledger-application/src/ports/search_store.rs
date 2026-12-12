use devledger_domain::decisions::DecisionId;
use devledger_domain::journal::JournalEntryId;
use devledger_domain::kanban::TaskId;
use devledger_domain::projects::ProjectId;
use devledger_domain::repositories::RepositoryId;

use super::StoreResult;
use crate::search::SearchQuery;

/// The kinds of thing a search can find, in the order results are grouped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SearchKind {
    Project,
    Repository,
    JournalEntry,
    Decision,
    NextAction,
}

impl SearchKind {
    pub const ALL: [Self; 5] = [
        Self::Project,
        Self::Repository,
        Self::JournalEntry,
        Self::Decision,
        Self::NextAction,
    ];
}

/// Somewhere in the application a search result can take the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchTarget {
    Project(ProjectId),
    Repository(RepositoryId),
    JournalEntry(JournalEntryId),
    Decision(DecisionId),
    /// A board task: the project whose board holds it, and the task. Search
    /// does not find tasks; links from next actions open them (ADR 0032).
    Task(ProjectId, TaskId),
}

/// One search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub kind: SearchKind,
    /// Where activating the result goes. `None` for the rare result with
    /// nowhere to show it (a next action linked to nothing).
    pub open: Option<SearchTarget>,
    pub title: String,
    /// A short qualifier shown beside the title: an ADR number, a
    /// repository's owner, "Archived", "Done".
    pub label: Option<String>,
    /// A short excerpt around the match on one line; empty if the title is
    /// the only place the words occur.
    pub snippet: String,
    /// The project this belongs to, when it has one, for display.
    pub project: Option<ProjectId>,
}

/// Full-text search over application-owned data and cached provider
/// metadata.
pub trait SearchStore: Send + Sync {
    /// The best `limit_per_kind` hits of each kind, grouped by kind (in
    /// [`SearchKind::ALL`] order) and best match first within a kind. Ranks
    /// of different kinds are not comparable, so they are never mixed.
    fn search(&self, query: &SearchQuery, limit_per_kind: usize) -> StoreResult<Vec<SearchHit>>;

    /// Rebuilds every index from the tables. Normal writes keep the indexes
    /// current on their own; this exists to repair them.
    fn rebuild_index(&self) -> StoreResult<()>;
}
