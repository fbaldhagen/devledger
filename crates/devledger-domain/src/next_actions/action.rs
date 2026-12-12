use std::str::FromStr;

use super::{ActionTitle, NextActionError};
use crate::common::{Id, Timestamp, UnknownVariant};
use crate::decisions::DecisionId;
use crate::journal::JournalEntryId;
use crate::kanban::TaskId;
use crate::projects::ProjectId;
use crate::repositories::RepositoryId;

/// The longest a description can be, in bytes of UTF-8 text.
pub const MAX_DESCRIPTION_BYTES: usize = 16 * 1024;

pub type NextActionId = Id<NextAction>;

/// Whether an action still needs doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActionStatus {
    #[default]
    Open,
    Done,
}

impl ActionStatus {
    /// Stable text (for logs and tests; persistence stores `completed_at`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Done => "done",
        }
    }
}

impl FromStr for ActionStatus {
    type Err = UnknownVariant;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "open" => Ok(Self::Open),
            "done" => Ok(Self::Done),
            _ => Err(UnknownVariant {
                kind: "action status",
            }),
        }
    }
}

/// What a person typed into a next-action form, before any rule is applied.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NextActionInput {
    pub title: String,
    /// Markdown source; may be empty.
    pub description: String,
    pub project: Option<ProjectId>,
    pub repository: Option<RepositoryId>,
    pub journal_entry: Option<JournalEntryId>,
    pub decision: Option<DecisionId>,
    /// A board task this action belongs to (it must be on the action's
    /// project's board; the application layer checks that).
    pub task: Option<TaskId>,
    pub status: ActionStatus,
}

/// Something still to do. It stands on its own: the project, repository,
/// journal entry and decision it names are optional context.
///
/// Whether it is done is derived from `completed_at`, so "done without a
/// completion time" cannot be represented.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextAction {
    pub id: NextActionId,
    pub title: ActionTitle,
    /// Markdown source. Never interpreted here; the UI renders it safely
    /// (see ADR 0031). Text saved before slice 29 was plain text, which
    /// reads the same as Markdown for ordinary sentences.
    pub description: String,
    pub project: Option<ProjectId>,
    pub repository: Option<RepositoryId>,
    pub journal_entry: Option<JournalEntryId>,
    pub decision: Option<DecisionId>,
    /// The board task it is linked to. The link is one way: the task does
    /// not own the action, and deleting the task only clears this field.
    pub task: Option<TaskId>,
    /// When it was marked done; `None` while it is open.
    pub completed_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

struct Content {
    title: ActionTitle,
    description: String,
    project: Option<ProjectId>,
    repository: Option<RepositoryId>,
    journal_entry: Option<JournalEntryId>,
    decision: Option<DecisionId>,
    task: Option<TaskId>,
    status: ActionStatus,
}

/// Line endings are stored as `\n` whatever the form produced.
fn normalise(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn validate(input: &NextActionInput) -> Result<Content, NextActionError> {
    let description = normalise(input.description.trim());
    if description.contains('\0') {
        return Err(NextActionError::DescriptionNul);
    }
    if description.len() > MAX_DESCRIPTION_BYTES {
        return Err(NextActionError::DescriptionTooLarge {
            max: MAX_DESCRIPTION_BYTES,
        });
    }
    Ok(Content {
        title: ActionTitle::new(&input.title)?,
        description,
        project: input.project,
        repository: input.repository,
        journal_entry: input.journal_entry,
        decision: input.decision,
        task: input.task,
        status: input.status,
    })
}

impl NextAction {
    /// A new action, created and last changed `now`. If the input says it is
    /// already done, it is completed `now`.
    pub fn create(input: &NextActionInput, now: Timestamp) -> Result<Self, NextActionError> {
        let content = validate(input)?;
        Ok(Self {
            id: NextActionId::generate(),
            title: content.title,
            description: content.description,
            project: content.project,
            repository: content.repository,
            journal_entry: content.journal_entry,
            decision: content.decision,
            task: content.task,
            completed_at: (content.status == ActionStatus::Done).then_some(now),
            created_at: now,
            updated_at: now,
        })
    }

    #[must_use]
    pub const fn status(&self) -> ActionStatus {
        if self.completed_at.is_some() {
            ActionStatus::Done
        } else {
            ActionStatus::Open
        }
    }

    /// Replaces the action's content. The id and creation time never change.
    /// Finishing an open action stamps `completed_at`; reopening clears it;
    /// saving a done action as done keeps its original completion time.
    /// `updated_at` moves only if something really differs. Returns whether
    /// anything changed. On error the action is untouched.
    pub fn revise(
        &mut self,
        input: &NextActionInput,
        now: Timestamp,
    ) -> Result<bool, NextActionError> {
        let content = validate(input)?;
        let completed_at = match (content.status, self.completed_at) {
            (ActionStatus::Open, _) => None,
            (ActionStatus::Done, Some(already)) => Some(already),
            (ActionStatus::Done, None) => Some(now),
        };
        let unchanged = self.title == content.title
            && self.description == content.description
            && self.project == content.project
            && self.repository == content.repository
            && self.journal_entry == content.journal_entry
            && self.decision == content.decision
            && self.task == content.task
            && self.completed_at == completed_at;
        if unchanged {
            return Ok(false);
        }
        self.title = content.title;
        self.description = content.description;
        self.project = content.project;
        self.repository = content.repository;
        self.journal_entry = content.journal_entry;
        self.decision = content.decision;
        self.task = content.task;
        self.completed_at = completed_at;
        self.updated_at = now;
        Ok(true)
    }

    /// The action as editable input.
    #[must_use]
    pub fn to_input(&self) -> NextActionInput {
        NextActionInput {
            title: self.title.to_string(),
            description: self.description.clone(),
            project: self.project,
            repository: self.repository,
            journal_entry: self.journal_entry,
            decision: self.decision,
            task: self.task,
            status: self.status(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_unix_millis(ms)
    }

    fn input(title: &str) -> NextActionInput {
        NextActionInput {
            title: title.to_owned(),
            ..NextActionInput::default()
        }
    }

    #[test]
    fn changing_only_the_task_is_a_change_and_the_same_task_is_not() {
        let mut action = NextAction::create(&input("A"), at(1)).unwrap();
        let mut changed = action.to_input();
        let task = TaskId::generate();
        changed.task = Some(task);
        assert!(action.revise(&changed, at(2)).unwrap());
        assert_eq!(action.task, Some(task));
        assert_eq!(action.updated_at, at(2));
        assert_eq!(action.to_input().task, Some(task), "the form sees the link");

        // The same content again moves nothing.
        assert!(!action.revise(&changed, at(3)).unwrap());
        assert_eq!(action.updated_at, at(2));

        // Clearing it is a change too.
        changed.task = None;
        assert!(action.revise(&changed, at(4)).unwrap());
        assert_eq!(action.task, None);
    }

    #[test]
    fn a_new_action_is_open_and_stamped() {
        let action = NextAction::create(&input("  Ship it "), at(10)).unwrap();
        assert_eq!(action.title.as_str(), "Ship it");
        assert_eq!(action.status(), ActionStatus::Open);
        assert_eq!(action.completed_at, None);
        assert_eq!((action.created_at, action.updated_at), (at(10), at(10)));
    }

    #[test]
    fn creating_as_done_completes_it_now() {
        let mut done = input("Already done");
        done.status = ActionStatus::Done;
        let action = NextAction::create(&done, at(10)).unwrap();
        assert_eq!(action.status(), ActionStatus::Done);
        assert_eq!(action.completed_at, Some(at(10)));
    }

    #[test]
    fn the_description_is_trimmed_and_uses_unix_line_endings() {
        let mut with_text = input("A");
        with_text.description = "  one\r\ntwo\rthree \n".to_owned();
        let action = NextAction::create(&with_text, at(1)).unwrap();
        assert_eq!(action.description, "one\ntwo\nthree");
    }

    #[test]
    fn bad_descriptions_are_refused() {
        let mut bad = input("A");
        bad.description = "x\0y".to_owned();
        assert_eq!(
            NextAction::create(&bad, at(1)),
            Err(NextActionError::DescriptionNul)
        );
        bad.description = "é".repeat(MAX_DESCRIPTION_BYTES / 2 + 1);
        assert_eq!(
            NextAction::create(&bad, at(1)),
            Err(NextActionError::DescriptionTooLarge {
                max: MAX_DESCRIPTION_BYTES
            })
        );
        bad.description = "a".repeat(MAX_DESCRIPTION_BYTES);
        assert!(NextAction::create(&bad, at(1)).is_ok());
    }

    #[test]
    fn finishing_stamps_the_time_and_reopening_clears_it() {
        let mut action = NextAction::create(&input("A"), at(1)).unwrap();
        let mut done = action.to_input();
        done.status = ActionStatus::Done;
        assert!(action.revise(&done, at(5)).unwrap());
        assert_eq!(action.completed_at, Some(at(5)));
        assert_eq!(action.updated_at, at(5));

        let mut reopened = action.to_input();
        reopened.status = ActionStatus::Open;
        assert!(action.revise(&reopened, at(9)).unwrap());
        assert_eq!(action.completed_at, None);
        assert_eq!(action.status(), ActionStatus::Open);
        assert_eq!(action.updated_at, at(9));
    }

    #[test]
    fn saving_a_done_action_again_keeps_its_completion_time() {
        let mut action = NextAction::create(&input("A"), at(1)).unwrap();
        let mut done = action.to_input();
        done.status = ActionStatus::Done;
        action.revise(&done, at(5)).unwrap();

        // Same content: nothing changes, nothing moves.
        assert!(!action.revise(&done, at(50)).unwrap());
        assert_eq!(action.completed_at, Some(at(5)));
        assert_eq!(action.updated_at, at(5));

        // A real edit of a done action still keeps when it was completed.
        done.title = "A, renamed".to_owned();
        assert!(action.revise(&done, at(60)).unwrap());
        assert_eq!(action.completed_at, Some(at(5)));
        assert_eq!(action.updated_at, at(60));
    }

    #[test]
    fn an_unchanged_revision_does_not_look_like_an_edit() {
        let mut action = NextAction::create(&input("A"), at(1)).unwrap();
        let same = action.to_input();
        assert!(!action.revise(&same, at(99)).unwrap());
        assert_eq!(action.updated_at, at(1));
    }

    #[test]
    fn a_failed_revision_leaves_the_action_untouched() {
        let mut action = NextAction::create(&input("A"), at(1)).unwrap();
        let before = action.clone();
        let mut bad = action.to_input();
        bad.title = "  ".to_owned();
        bad.status = ActionStatus::Done;
        assert_eq!(action.revise(&bad, at(9)), Err(NextActionError::EmptyTitle));
        assert_eq!(action, before);
    }

    #[test]
    fn links_round_trip_through_input() {
        let mut linked = input("A");
        linked.project = Some(ProjectId::generate());
        linked.repository = Some(RepositoryId::generate());
        linked.journal_entry = Some(JournalEntryId::generate());
        linked.decision = Some(DecisionId::generate());
        let action = NextAction::create(&linked, at(1)).unwrap();
        assert_eq!(action.to_input(), linked);
    }

    #[test]
    fn statuses_parse_from_their_stable_text() {
        for status in [ActionStatus::Open, ActionStatus::Done] {
            assert_eq!(status.as_str().parse::<ActionStatus>(), Ok(status));
        }
        assert!("blocked".parse::<ActionStatus>().is_err());
    }
}
