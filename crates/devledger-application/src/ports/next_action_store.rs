use devledger_domain::decisions::DecisionId;
use devledger_domain::journal::JournalEntryId;
use devledger_domain::kanban::TaskId;
use devledger_domain::next_actions::{NextAction, NextActionId};
use devledger_domain::projects::ProjectId;
use devledger_domain::repositories::RepositoryId;

use super::StoreResult;

/// Which next actions a listing should return.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionScope {
    All,
    Project(ProjectId),
    Repository(RepositoryId),
    JournalEntry(JournalEntryId),
    Decision(DecisionId),
    /// The actions linked to one board task.
    Task(TaskId),
}

/// Persistence of next actions.
pub trait NextActionStore: Send + Sync {
    /// Stores a new action. Fails with `Conflict` if the project, repository,
    /// journal entry, decision or task it names does not exist.
    fn insert_action(&self, action: &NextAction) -> StoreResult<()>;

    /// Replaces an action. `NotFound` if it does not exist; `Conflict` as for
    /// [`insert_action`](Self::insert_action).
    fn update_action(&self, action: &NextAction) -> StoreResult<()>;

    /// Deletes an action. `NotFound` if it does not exist.
    fn delete_action(&self, id: NextActionId) -> StoreResult<()>;

    fn get_action(&self, id: NextActionId) -> StoreResult<Option<NextAction>>;

    /// The actions in `scope`, open ones first. Open actions are in the order
    /// they were created, oldest first, so a checklist does not reshuffle
    /// when an item is edited; done ones follow, most recently completed
    /// first. Ties are broken by id.
    fn list_actions(&self, scope: ActionScope) -> StoreResult<Vec<NextAction>>;

    /// The project a decision belongs to, or `None` if there is no such
    /// decision. Needed to keep an action and its decision in one project.
    fn decision_project(&self, decision: DecisionId) -> StoreResult<Option<ProjectId>>;

    /// The project whose board holds a task, or `None` if there is no such
    /// task. Needed to keep an action and its task in one project.
    fn task_project(&self, task: TaskId) -> StoreResult<Option<ProjectId>>;
}
