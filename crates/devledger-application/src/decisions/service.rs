use std::sync::Arc;

use devledger_domain::decisions::{Decision, DecisionId, DecisionInput, DecisionNumber};
use devledger_domain::journal::JournalEntryId;

use crate::error::{ApplicationError, ApplicationResult};
use crate::ports::{Clock, DecisionStore, DecisionSummary};

/// How far a chain of replacements is followed when looking for a circle.
/// Real chains are a handful long; this only bounds a corrupted database.
const MAX_CHAIN: usize = 1_000;

/// Use cases for decisions.
///
/// All methods are synchronous and touch SQLite; call them from the UI
/// through the blocking-work helper, like the other CRUD services.
#[derive(Clone)]
pub struct DecisionService {
    store: Arc<dyn DecisionStore>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for DecisionService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DecisionService").finish_non_exhaustive()
    }
}

impl DecisionService {
    #[must_use]
    pub fn new(store: Arc<dyn DecisionStore>, clock: Arc<dyn Clock>) -> Self {
        Self { store, clock }
    }

    /// Records a new decision and gives it the next number in its project.
    /// Nothing is stored if the input breaks a rule or names something that
    /// does not exist.
    pub fn create(&self, input: &DecisionInput) -> ApplicationResult<Decision> {
        // Without a project there is no number to ask for; the domain then
        // reports the first problem with the input, whichever it is.
        let number = match input.project {
            Some(project) => self.store.next_decision_number(project)?,
            None => DecisionNumber::FIRST,
        };
        let decision = Decision::create(input, number, self.clock.now())?;
        self.check_replacement(&decision)?;
        self.store.insert_decision(&decision)?;
        Ok(decision)
    }

    /// Replaces a decision's content. The number, project and creation time
    /// are kept, and the "changed" time moves only if something really
    /// differs: saving an unchanged decision writes nothing.
    ///
    /// Concurrent editors are not detected: the last save wins.
    pub fn update(&self, id: DecisionId, input: &DecisionInput) -> ApplicationResult<Decision> {
        let mut decision = self
            .store
            .get_decision(id)?
            .ok_or(ApplicationError::NotFound { entity: "decision" })?;
        if decision.revise(input, self.clock.now())? {
            self.check_replacement(&decision)?;
            self.store.update_decision(&decision)?;
        }
        Ok(decision)
    }

    pub fn delete(&self, id: DecisionId) -> ApplicationResult<()> {
        Ok(self.store.delete_decision(id)?)
    }

    pub fn get(&self, id: DecisionId) -> ApplicationResult<Option<Decision>> {
        Ok(self.store.get_decision(id)?)
    }

    /// Every decision, most recently changed first.
    pub fn list(&self) -> ApplicationResult<Vec<Decision>> {
        Ok(self.store.list_decisions()?)
    }

    /// The decisions that list a journal entry among their related entries,
    /// most recently changed first.
    pub fn mentioning_entry(
        &self,
        entry: JournalEntryId,
    ) -> ApplicationResult<Vec<DecisionSummary>> {
        Ok(self.store.list_decisions_linking(entry)?)
    }

    /// A replacement must exist, belong to the same project, and not lead
    /// back to the decision it replaces.
    fn check_replacement(&self, decision: &Decision) -> ApplicationResult<()> {
        let Some(first) = decision.superseded_by else {
            return Ok(());
        };
        let mut next = Some(first);
        for _ in 0..MAX_CHAIN {
            let Some(id) = next else {
                return Ok(());
            };
            if id == decision.id {
                return Err(ApplicationError::Conflict {
                    reason: "that would make decisions replace each other in a circle",
                });
            }
            let Some(replacement) = self.store.get_decision(id)? else {
                return Err(ApplicationError::NotFound {
                    entity: "replacement decision",
                });
            };
            if replacement.project != decision.project {
                return Err(ApplicationError::Conflict {
                    reason: "a decision can only be replaced by one in the same project",
                });
            }
            next = replacement.superseded_by;
        }
        Err(ApplicationError::Conflict {
            reason: "the chain of replacements is too long to follow",
        })
    }
}
