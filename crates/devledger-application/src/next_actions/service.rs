use std::sync::Arc;

use devledger_domain::next_actions::{
    ActionStatus, NextAction, NextActionError, NextActionId, NextActionInput,
};

use crate::error::{ApplicationError, ApplicationResult};
use crate::ports::{ActionScope, Clock, NextActionStore};

/// Use cases for next actions.
///
/// All methods are synchronous and touch SQLite; call them from the UI
/// through the blocking-work helper, like the other CRUD services.
#[derive(Clone)]
pub struct NextActionService {
    store: Arc<dyn NextActionStore>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for NextActionService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NextActionService").finish_non_exhaustive()
    }
}

impl NextActionService {
    #[must_use]
    pub fn new(store: Arc<dyn NextActionStore>, clock: Arc<dyn Clock>) -> Self {
        Self { store, clock }
    }

    /// Records a new action. Nothing is stored if the input breaks a rule or
    /// names something that does not exist.
    pub fn create(&self, input: &NextActionInput) -> ApplicationResult<NextAction> {
        let input = self.align_with_decision(input)?;
        let action = NextAction::create(&input, self.clock.now())?;
        self.store.insert_action(&action)?;
        Ok(action)
    }

    /// Replaces an action's content. The creation time is kept; the "changed"
    /// time moves only if something really differs, and saving an unchanged
    /// action writes nothing.
    pub fn update(
        &self,
        id: NextActionId,
        input: &NextActionInput,
    ) -> ApplicationResult<NextAction> {
        let mut action = self.load(id)?;
        let input = self.align_with_decision(input)?;
        if action.revise(&input, self.clock.now())? {
            self.store.update_action(&action)?;
        }
        Ok(action)
    }

    /// Marks an action done or open again, leaving everything else alone.
    pub fn set_status(
        &self,
        id: NextActionId,
        status: ActionStatus,
    ) -> ApplicationResult<NextAction> {
        let mut input = self.load(id)?.to_input();
        input.status = status;
        self.update(id, &input)
    }

    pub fn delete(&self, id: NextActionId) -> ApplicationResult<()> {
        Ok(self.store.delete_action(id)?)
    }

    pub fn get(&self, id: NextActionId) -> ApplicationResult<Option<NextAction>> {
        Ok(self.store.get_action(id)?)
    }

    /// The actions in `scope`: open ones oldest first, then done ones.
    pub fn list(&self, scope: ActionScope) -> ApplicationResult<Vec<NextAction>> {
        Ok(self.store.list_actions(scope)?)
    }

    fn load(&self, id: NextActionId) -> ApplicationResult<NextAction> {
        self.store
            .get_action(id)?
            .ok_or(ApplicationError::NotFound {
                entity: "next action",
            })
    }

    /// A decision, or a board task, always belongs to a project, so an
    /// action linked to one is in that project: a missing project is filled
    /// in, a different one is refused. (Journal entries have no such rule: an
    /// entry can be moved between projects, so its actions would otherwise
    /// become uneditable.)
    fn align_with_decision(&self, input: &NextActionInput) -> ApplicationResult<NextActionInput> {
        let mut input = input.clone();
        if let Some(decision) = input.decision {
            let Some(project) = self.store.decision_project(decision)? else {
                return Err(ApplicationError::NotFound { entity: "decision" });
            };
            match input.project {
                None => input.project = Some(project),
                Some(chosen) if chosen != project => {
                    return Err(NextActionError::DecisionInOtherProject.into());
                }
                Some(_) => {}
            }
        }
        if let Some(task) = input.task {
            let Some(project) = self.store.task_project(task)? else {
                return Err(ApplicationError::NotFound { entity: "task" });
            };
            match input.project {
                None => input.project = Some(project),
                Some(chosen) if chosen != project => {
                    return Err(NextActionError::TaskInOtherProject.into());
                }
                Some(_) => {}
            }
        }
        Ok(input)
    }
}
