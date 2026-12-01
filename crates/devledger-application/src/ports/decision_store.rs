use devledger_domain::decisions::{Decision, DecisionId, DecisionNumber};
use devledger_domain::projects::ProjectId;

use super::StoreResult;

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
}
