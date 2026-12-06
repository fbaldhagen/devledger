use devledger_domain::common::Timestamp;
use devledger_domain::decisions::{
    Decision, DecisionId, DecisionNumber, DecisionStatus, DecisionTitle,
};
use devledger_domain::journal::JournalEntryId;
use devledger_domain::projects::ProjectId;

use super::StoreResult;

/// What a list of "decisions that mention this entry" needs: enough to name a
/// decision and open it, without its five texts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionSummary {
    pub id: DecisionId,
    pub project: ProjectId,
    pub number: DecisionNumber,
    pub title: DecisionTitle,
    pub status: DecisionStatus,
}

/// A decision as an overview lists it: enough to name it, open it and say
/// when it last changed, without its five texts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentDecision {
    pub summary: DecisionSummary,
    pub updated_at: Timestamp,
}

/// Persistence of architectural decision records.
pub trait DecisionStore: Send + Sync {
    /// The number the next decision of `project` will get: one more than any
    /// number the project has ever used, so a deleted decision's number is
    /// never handed out again. It reserves nothing; [`insert_decision`]
    /// checks the number again.
    ///
    /// [`insert_decision`]: Self::insert_decision
    fn next_decision_number(&self, project: ProjectId) -> StoreResult<DecisionNumber>;

    /// Stores a new decision with its journal links and uses up its number,
    /// together. Fails with `Conflict` if the number is not the project's
    /// next one, or if the project, repository, replacement or a linked
    /// journal entry does not exist.
    fn insert_decision(&self, decision: &Decision) -> StoreResult<()>;

    /// Replaces a decision's content and links together. The number and
    /// project are never written. `NotFound` if it does not exist; `Conflict`
    /// as for [`insert_decision`](Self::insert_decision).
    fn update_decision(&self, decision: &Decision) -> StoreResult<()>;

    /// Deletes a decision. Decisions that named it as their replacement keep
    /// their status and lose the link. `NotFound` if it does not exist.
    fn delete_decision(&self, id: DecisionId) -> StoreResult<()>;

    fn get_decision(&self, id: DecisionId) -> StoreResult<Option<Decision>>;

    /// Every decision, most recently changed first.
    fn list_decisions(&self) -> StoreResult<Vec<Decision>>;

    /// The decisions that list `entry` among their related journal entries,
    /// most recently changed first. Empty if there are none or the entry does
    /// not exist.
    fn list_decisions_linking(&self, entry: JournalEntryId) -> StoreResult<Vec<DecisionSummary>>;

    /// The decisions changed most recently, newest first, at most `limit`.
    /// The five texts are never read.
    fn list_recent_decisions(&self, limit: usize) -> StoreResult<Vec<RecentDecision>>;

    /// Like [`list_recent_decisions`](Self::list_recent_decisions), for one
    /// project's decisions only.
    fn list_recent_decisions_in_project(
        &self,
        project: ProjectId,
        limit: usize,
    ) -> StoreResult<Vec<RecentDecision>>;
}
