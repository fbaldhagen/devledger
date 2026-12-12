use super::{ColumnId, KanbanError, TaskTitle};
use crate::common::{Id, Timestamp};
use crate::decisions::DecisionId;
use crate::journal::JournalEntryId;
use crate::repositories::RepositoryId;

/// The longest a description can be, in bytes of UTF-8 text.
pub const MAX_DESCRIPTION_BYTES: usize = 16 * 1024;

pub type TaskId = Id<Task>;

/// What a person typed into a task form, before any rule is applied. The
/// column is not part of it: moving a task is a separate operation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TaskInput {
    pub title: String,
    /// Markdown source; may be empty.
    pub description: String,
    pub repository: Option<RepositoryId>,
    pub journal_entry: Option<JournalEntryId>,
    pub decision: Option<DecisionId>,
}

/// A card on a board. Its place in its column is the store's listing order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub id: TaskId,
    pub column: ColumnId,
    pub title: TaskTitle,
    /// Markdown source. Never interpreted here; the UI renders it safely
    /// (ADR 0032). Text saved before slice 30 was plain text, which reads
    /// the same as Markdown for ordinary sentences.
    pub description: String,
    pub repository: Option<RepositoryId>,
    pub journal_entry: Option<JournalEntryId>,
    pub decision: Option<DecisionId>,
    pub created_at: Timestamp,
    /// When its content last changed. Moving a card does not count.
    pub updated_at: Timestamp,
}

/// Line endings are stored as `\n` whatever the form produced.
fn normalise(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn validate(input: &TaskInput) -> Result<(TaskTitle, String), KanbanError> {
    let description = normalise(input.description.trim());
    if description.contains('\0') {
        return Err(KanbanError::DescriptionNul);
    }
    if description.len() > MAX_DESCRIPTION_BYTES {
        return Err(KanbanError::DescriptionTooLarge {
            max: MAX_DESCRIPTION_BYTES,
        });
    }
    Ok((TaskTitle::new(&input.title)?, description))
}

impl Task {
    /// A new task in `column`, created and last changed `now`.
    pub fn create(
        column: ColumnId,
        input: &TaskInput,
        now: Timestamp,
    ) -> Result<Self, KanbanError> {
        let (title, description) = validate(input)?;
        Ok(Self {
            id: TaskId::generate(),
            column,
            title,
            description,
            repository: input.repository,
            journal_entry: input.journal_entry,
            decision: input.decision,
            created_at: now,
            updated_at: now,
        })
    }

    /// Replaces the content. Returns whether anything differs; if not, or on
    /// an error, the task is untouched (`updated_at` does not move).
    pub fn revise(&mut self, input: &TaskInput, now: Timestamp) -> Result<bool, KanbanError> {
        let (title, description) = validate(input)?;
        let unchanged = title == self.title
            && description == self.description
            && input.repository == self.repository
            && input.journal_entry == self.journal_entry
            && input.decision == self.decision;
        if unchanged {
            return Ok(false);
        }
        self.title = title;
        self.description = description;
        self.repository = input.repository;
        self.journal_entry = input.journal_entry;
        self.decision = input.decision;
        self.updated_at = now;
        Ok(true)
    }

    /// The task as a form would hold it, for editing.
    #[must_use]
    pub fn to_input(&self) -> TaskInput {
        TaskInput {
            title: self.title.to_string(),
            description: self.description.clone(),
            repository: self.repository,
            journal_entry: self.journal_entry,
            decision: self.decision,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_unix_millis(ms)
    }

    fn input(title: &str) -> TaskInput {
        TaskInput {
            title: title.to_owned(),
            ..TaskInput::default()
        }
    }

    #[test]
    fn a_new_task_is_trimmed_and_stamped() {
        let column = ColumnId::generate();
        let task = Task::create(
            column,
            &TaskInput {
                description: "  a\r\nb\rc  ".to_owned(),
                ..input("  Ship  ")
            },
            at(7),
        )
        .unwrap();
        assert_eq!(task.title.as_str(), "Ship");
        assert_eq!(task.description, "a\nb\nc");
        assert_eq!(task.column, column);
        assert_eq!((task.created_at, task.updated_at), (at(7), at(7)));
    }

    #[test]
    fn bad_descriptions_are_refused() {
        let column = ColumnId::generate();
        let nul = TaskInput {
            description: "a\0b".to_owned(),
            ..input("x")
        };
        assert_eq!(
            Task::create(column, &nul, at(1)),
            Err(KanbanError::DescriptionNul)
        );
        let at_limit = TaskInput {
            description: "é".repeat(MAX_DESCRIPTION_BYTES / 2),
            ..input("x")
        };
        assert!(Task::create(column, &at_limit, at(1)).is_ok());
        let over = TaskInput {
            description: format!("{}a", at_limit.description),
            ..input("x")
        };
        assert_eq!(
            Task::create(column, &over, at(1)),
            Err(KanbanError::DescriptionTooLarge {
                max: MAX_DESCRIPTION_BYTES
            })
        );
    }

    #[test]
    fn revising_moves_the_changed_time_only_on_a_real_change() {
        let mut task = Task::create(ColumnId::generate(), &input("Ship"), at(1)).unwrap();
        assert_eq!(task.revise(&task.to_input(), at(2)), Ok(false));
        assert_eq!(task.updated_at, at(1));
        assert_eq!(task.revise(&input("  Ship "), at(2)), Ok(false));

        for changed in [
            input("Ship it"),
            TaskInput {
                description: "more".to_owned(),
                ..input("Ship")
            },
            TaskInput {
                repository: Some(RepositoryId::generate()),
                ..input("Ship")
            },
            TaskInput {
                journal_entry: Some(JournalEntryId::generate()),
                ..input("Ship")
            },
            TaskInput {
                decision: Some(DecisionId::generate()),
                ..input("Ship")
            },
        ] {
            let mut copy = task.clone();
            assert_eq!(copy.revise(&changed, at(9)), Ok(true), "{changed:?}");
            assert_eq!(copy.updated_at, at(9));
            assert_eq!(copy.created_at, at(1));
        }
    }

    #[test]
    fn a_refused_revision_leaves_the_task_alone() {
        let mut task = Task::create(ColumnId::generate(), &input("Ship"), at(1)).unwrap();
        let before = task.clone();
        assert_eq!(task.revise(&input(""), at(5)), Err(KanbanError::EmptyTitle));
        assert_eq!(task, before);
    }
}
