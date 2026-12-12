//! Translating application errors into messages for people.

use std::time::Duration;

use devledger_application::ApplicationError;
use devledger_application::ports::{CredentialError, ExportError, GitHubError};
use devledger_domain::common::NameError;
use devledger_domain::common::PathError;
use devledger_domain::decisions::DecisionError;
use devledger_domain::journal::JournalError;
use devledger_domain::kanban::KanbanError;
use devledger_domain::next_actions::NextActionError;

use crate::text::sentence;

/// What to tell the person when a next action cannot be saved.
fn next_action_message(error: &NextActionError) -> String {
    match error {
        NextActionError::EmptyTitle => "Give the next action a title.".to_owned(),
        NextActionError::TitleTooLong { max } => {
            format!("The title is too long. Use at most {max} characters.")
        }
        NextActionError::TitleControlCharacters => {
            "The title must be a single line without control characters.".to_owned()
        }
        NextActionError::DescriptionTooLarge { max } => format!(
            "The description is too large. The limit is {} KiB.",
            max / 1024
        ),
        NextActionError::DescriptionNul => {
            "The description contains a NUL character, which cannot be stored.".to_owned()
        }
        NextActionError::DecisionInOtherProject => {
            "That decision belongs to a different project.".to_owned()
        }
        NextActionError::TaskInOtherProject => {
            "That task is on a different project’s board.".to_owned()
        }
    }
}

/// What to tell the person when a board, column or task cannot be changed.
fn kanban_message(error: &KanbanError) -> String {
    match error {
        KanbanError::EmptyColumnName => "Give the column a name.".to_owned(),
        KanbanError::ColumnNameTooLong { max } => {
            format!("The column name is too long. Use at most {max} characters.")
        }
        KanbanError::ColumnNameControlCharacters => {
            "The column name must be a single line without control characters.".to_owned()
        }
        KanbanError::DuplicateColumnName => {
            "This board already has a column with that name.".to_owned()
        }
        KanbanError::TooManyColumns { max } => {
            format!("A board can have at most {max} columns.")
        }
        KanbanError::ColumnNotEmpty => {
            "Move or delete this column’s tasks first; only an empty column can be deleted."
                .to_owned()
        }
        KanbanError::LastColumn => "A board needs at least one column.".to_owned(),
        KanbanError::ColumnInOtherProject => {
            "That column belongs to a different project.".to_owned()
        }
        KanbanError::EmptyTitle => "Give the task a title.".to_owned(),
        KanbanError::TitleTooLong { max } => {
            format!("The title is too long. Use at most {max} characters.")
        }
        KanbanError::TitleControlCharacters => {
            "The title must be a single line without control characters.".to_owned()
        }
        KanbanError::DescriptionTooLarge { max } => format!(
            "The description is too large. The limit is {} KiB.",
            max / 1024
        ),
        KanbanError::DescriptionNul => {
            "The description contains a NUL character, which cannot be stored.".to_owned()
        }
        KanbanError::DecisionInOtherProject => {
            "That decision belongs to a different project.".to_owned()
        }
    }
}

/// What to tell the person when a decision cannot be saved.
fn decision_message(error: &DecisionError) -> String {
    match error {
        DecisionError::EmptyTitle => "Give the decision a title.".to_owned(),
        DecisionError::TitleTooLong { max } => {
            format!("The title is too long. Use at most {max} characters.")
        }
        DecisionError::TitleControlCharacters => {
            "The title must be a single line without control characters.".to_owned()
        }
        DecisionError::TextTooLarge { field, max } => format!(
            "The {field} text is too large. The limit is {} KiB.",
            max / 1024
        ),
        DecisionError::TextNul { field } => {
            format!("The {field} text contains a NUL character, which cannot be stored.")
        }
        DecisionError::MissingProject => "Choose the project this decision belongs to.".to_owned(),
        DecisionError::ProjectCannotChange => {
            "A decision stays in the project it was created in.".to_owned()
        }
        DecisionError::ReplacementNeedsSupersededStatus => {
            "Only a superseded decision can name the decision that replaced it.".to_owned()
        }
        DecisionError::ReplacesItself => "A decision cannot replace itself.".to_owned(),
        DecisionError::TooManyRelatedEntries { max } => {
            format!("Link at most {max} journal entries to one decision.")
        }
    }
}

/// What to tell the person when a journal entry cannot be saved.
fn journal_message(error: &JournalError) -> String {
    match error {
        JournalError::EmptyTitle => "Give the entry a title.".to_owned(),
        JournalError::TitleTooLong { max } => {
            format!("The title is too long. Use at most {max} characters.")
        }
        JournalError::TitleControlCharacters => {
            "The title must be a single line without control characters.".to_owned()
        }
        JournalError::BodyTooLarge { max } => {
            format!("The entry is too large. The limit is {} KiB.", max / 1024)
        }
        JournalError::BodyNul => {
            "The entry contains a NUL character, which cannot be stored.".to_owned()
        }
        JournalError::EmptyTag => "A tag cannot be empty.".to_owned(),
        JournalError::TagTooLong { max } => {
            format!("A tag is too long. Use at most {max} characters.")
        }
        JournalError::TagCharacters => {
            "Tags cannot contain commas or control characters.".to_owned()
        }
        JournalError::TooManyTags { max } => format!("Use at most {max} tags."),
        JournalError::InvalidCommit => {
            "A commit reference is 7 to 64 hexadecimal characters (0–9, a–f).".to_owned()
        }
        JournalError::InvalidBranch => {
            "That is not a usable branch name (no spaces, “..”, or leading “-”).".to_owned()
        }
    }
}

/// Returns a short, actionable message suitable for showing in the UI.
///
/// Technical details of unexpected failures are written to the log, never
/// shown to the user.
pub fn user_message(error: &ApplicationError) -> String {
    match error {
        ApplicationError::InvalidName(NameError::Empty) => "Please enter a name.".to_owned(),
        ApplicationError::InvalidName(NameError::TooLong { max }) => {
            format!("That name is too long. Use at most {max} characters.")
        }
        ApplicationError::InvalidName(NameError::ContainsControlCharacters) => {
            "Names cannot contain control characters.".to_owned()
        }
        ApplicationError::InvalidPath(PathError::NotAbsolute) => {
            "Choose a folder with an absolute path.".to_owned()
        }
        ApplicationError::InvalidPath(PathError::ContainsParentDirectory) => {
            "The folder path must not contain “..”.".to_owned()
        }
        ApplicationError::Journal(error) => journal_message(error),
        ApplicationError::Decision(error) => decision_message(error),
        ApplicationError::NextAction(error) => next_action_message(error),
        ApplicationError::Kanban(error) => kanban_message(error),
        ApplicationError::Export(error) => export_message(error),
        ApplicationError::Git(error) => sentence(&error.to_string()),
        ApplicationError::GitHub(error) => github_message(error),
        ApplicationError::Credentials(CredentialError::Unavailable) => {
            "The system keyring is locked or unavailable. Unlock it and try again.".to_owned()
        }
        ApplicationError::Credentials(CredentialError::Failed) => {
            "The system keyring reported an error. See the log for details.".to_owned()
        }
        ApplicationError::EmptyToken(_) => "Paste a token first.".to_owned(),
        ApplicationError::Cancelled => "Cancelled.".to_owned(),
        ApplicationError::NotFound { entity } => {
            format!("That {entity} no longer exists. Refresh the view and try again.")
        }
        ApplicationError::Conflict { reason } => sentence(reason),
        ApplicationError::Unavailable { resource, source } => {
            tracing::error!(resource, error = %source, "operation failed");
            format!("DevLedger couldn’t use its {resource}. See the log for details.")
        }
    }
}

/// What to tell the person when an export or a backup could not be written.
/// Nothing is ever left half-written when this appears.
fn export_message(error: &ExportError) -> String {
    use std::io::ErrorKind;
    match error {
        ExportError::NotAFolder => {
            "That location is not a folder. Choose a folder and try again.".to_owned()
        }
        ExportError::NamesTaken => {
            "That folder already holds too many items with the same name. Choose another folder."
                .to_owned()
        }
        ExportError::BackupInvalid => {
            "The backup did not pass its own check, so it was discarded and nothing was saved. \
             Try again, and make sure the disk has room."
                .to_owned()
        }
        ExportError::Io(io) => match io.kind() {
            ErrorKind::PermissionDenied => {
                "DevLedger isn’t allowed to write there. Choose another folder.".to_owned()
            }
            ErrorKind::StorageFull => {
                "There isn’t enough space on that disk. Nothing was saved.".to_owned()
            }
            ErrorKind::ReadOnlyFilesystem => {
                "That location is read-only. Choose another folder.".to_owned()
            }
            _ => {
                tracing::error!(error = %io, "writing an export or backup failed");
                "The files could not be written. Nothing was saved. See the log for details."
                    .to_owned()
            }
        },
        ExportError::UnsafePath | ExportError::Store(_) | ExportError::Database(_) => {
            tracing::error!(error = ?error, "export or backup failed");
            "The export could not be completed. Nothing was saved. See the log for details."
                .to_owned()
        }
    }
}

fn github_message(error: &GitHubError) -> String {
    match error {
        GitHubError::NotConfigured => {
            "GitHub sign-in isn’t set up in this build. You can still sign in with an access token."
                .to_owned()
        }
        GitHubError::Network => {
            "Couldn’t reach GitHub. Check your internet connection and try again.".to_owned()
        }
        GitHubError::Unauthorized => {
            "GitHub didn’t accept that token. Check that it is correct and has not expired."
                .to_owned()
        }
        GitHubError::RateLimited { retry_after } => match retry_after {
            Some(wait) => format!(
                "GitHub is limiting requests. Try again in {}.",
                wait_text(*wait)
            ),
            None => "GitHub is limiting requests. Try again later.".to_owned(),
        },
        GitHubError::Rejected(code) => format!("GitHub refused the request (HTTP {code})."),
        GitHubError::InvalidResponse => {
            "GitHub sent a response DevLedger couldn’t understand.".to_owned()
        }
        GitHubError::DeviceFlowDisabled => {
            "Device sign-in is turned off for this app on GitHub. Use an access token instead."
                .to_owned()
        }
        GitHubError::AccessDenied => "The sign-in was declined on GitHub.".to_owned(),
        GitHubError::CodeExpired => "The sign-in code expired. Start again.".to_owned(),
    }
}

/// "about 2 minutes", "under a minute".
fn wait_text(wait: Duration) -> String {
    let minutes = wait.as_secs().div_ceil(60);
    match minutes {
        0 | 1 => "about a minute".to_owned(),
        n => format!("about {n} minutes"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_journal_problem_gets_a_specific_sentence() {
        let problems = [
            JournalError::EmptyTitle,
            JournalError::TitleTooLong { max: 200 },
            JournalError::TitleControlCharacters,
            JournalError::BodyTooLarge { max: 1_048_576 },
            JournalError::BodyNul,
            JournalError::EmptyTag,
            JournalError::TagTooLong { max: 40 },
            JournalError::TagCharacters,
            JournalError::TooManyTags { max: 20 },
            JournalError::InvalidCommit,
            JournalError::InvalidBranch,
        ];
        let messages: Vec<String> = problems
            .into_iter()
            .map(|p| user_message(&ApplicationError::Journal(p)))
            .collect();
        for message in &messages {
            assert!(message.ends_with('.') && message.len() > 10, "{message}");
        }
        let distinct: std::collections::HashSet<_> = messages.iter().collect();
        assert_eq!(
            distinct.len(),
            messages.len(),
            "each problem reads differently"
        );
        assert!(messages[3].contains("1024 KiB"), "{}", messages[3]);
    }

    #[test]
    fn every_board_problem_gets_a_specific_sentence() {
        let problems = [
            KanbanError::EmptyColumnName,
            KanbanError::ColumnNameTooLong { max: 40 },
            KanbanError::ColumnNameControlCharacters,
            KanbanError::DuplicateColumnName,
            KanbanError::TooManyColumns { max: 12 },
            KanbanError::ColumnNotEmpty,
            KanbanError::LastColumn,
            KanbanError::ColumnInOtherProject,
            KanbanError::EmptyTitle,
            KanbanError::TitleTooLong { max: 200 },
            KanbanError::TitleControlCharacters,
            KanbanError::DescriptionTooLarge { max: 16_384 },
            KanbanError::DescriptionNul,
            KanbanError::DecisionInOtherProject,
        ];
        let messages: Vec<String> = problems
            .into_iter()
            .map(|p| user_message(&ApplicationError::Kanban(p)))
            .collect();
        for message in &messages {
            assert!(!message.contains("invalid board change"), "{message}");
        }
        let unique: std::collections::HashSet<_> = messages.iter().collect();
        assert_eq!(
            unique.len(),
            messages.len(),
            "each problem has its own words"
        );
        assert!(messages.iter().any(|m| m.contains("40")));
        assert!(messages.iter().any(|m| m.contains("12")));
    }

    #[test]
    fn every_next_action_problem_gets_a_specific_sentence() {
        let problems = [
            NextActionError::EmptyTitle,
            NextActionError::TitleTooLong { max: 200 },
            NextActionError::TitleControlCharacters,
            NextActionError::DescriptionTooLarge { max: 16_384 },
            NextActionError::DescriptionNul,
            NextActionError::DecisionInOtherProject,
            NextActionError::TaskInOtherProject,
        ];
        let messages: Vec<String> = problems
            .into_iter()
            .map(|p| user_message(&ApplicationError::NextAction(p)))
            .collect();
        for message in &messages {
            assert!(message.ends_with('.') && message.len() > 10, "{message}");
        }
        let distinct: std::collections::HashSet<_> = messages.iter().collect();
        assert_eq!(distinct.len(), messages.len());
        assert!(messages[3].contains("16 KiB"), "{}", messages[3]);
    }

    #[test]
    fn every_decision_problem_gets_a_specific_sentence() {
        use devledger_domain::decisions::TextField;
        let problems = [
            DecisionError::EmptyTitle,
            DecisionError::TitleTooLong { max: 200 },
            DecisionError::TitleControlCharacters,
            DecisionError::TextTooLarge {
                field: TextField::Rationale,
                max: 262_144,
            },
            DecisionError::TextNul {
                field: TextField::Context,
            },
            DecisionError::MissingProject,
            DecisionError::ProjectCannotChange,
            DecisionError::ReplacementNeedsSupersededStatus,
            DecisionError::ReplacesItself,
            DecisionError::TooManyRelatedEntries { max: 50 },
        ];
        let messages: Vec<String> = problems
            .into_iter()
            .map(|p| user_message(&ApplicationError::Decision(p)))
            .collect();
        for message in &messages {
            assert!(message.ends_with('.') && message.len() > 10, "{message}");
        }
        let distinct: std::collections::HashSet<_> = messages.iter().collect();
        assert_eq!(
            distinct.len(),
            messages.len(),
            "each problem reads differently"
        );
        assert!(messages[3].contains("rationale") && messages[3].contains("256 KiB"));
        assert!(messages[4].contains("context"));
    }

    #[test]
    fn explains_name_problems() {
        let empty = ApplicationError::InvalidName(NameError::Empty);
        assert_eq!(user_message(&empty), "Please enter a name.");

        let long = ApplicationError::InvalidName(NameError::TooLong { max: 120 });
        assert!(user_message(&long).contains("120"));
    }

    #[test]
    fn conflicts_become_sentences() {
        let error = ApplicationError::Conflict {
            reason: "repository is already linked",
        };
        assert_eq!(user_message(&error), "Repository is already linked.");
    }

    #[test]
    fn git_problems_read_as_sentences() {
        use devledger_application::ports::GitError;
        let error = ApplicationError::Git(GitError::NotARepository);
        assert_eq!(user_message(&error), "This folder is not a Git repository.");
    }

    #[test]
    fn missing_entities_suggest_refreshing() {
        let error = ApplicationError::NotFound { entity: "project" };
        assert!(user_message(&error).starts_with("That project no longer exists"));
    }

    #[test]
    fn technical_details_are_not_shown() {
        let error = ApplicationError::Unavailable {
            resource: "storage",
            source: "disk I/O error at /secret/path".into(),
        };
        let message = user_message(&error);
        assert!(message.contains("storage"));
        assert!(!message.contains("/secret/path"));
    }

    #[test]
    fn github_and_keyring_problems_are_actionable() {
        let rate = ApplicationError::GitHub(GitHubError::RateLimited {
            retry_after: Some(Duration::from_secs(150)),
        });
        assert_eq!(
            user_message(&rate),
            "GitHub is limiting requests. Try again in about 3 minutes."
        );
        let soon = ApplicationError::GitHub(GitHubError::RateLimited {
            retry_after: Some(Duration::from_secs(5)),
        });
        assert!(user_message(&soon).contains("about a minute"));

        assert!(
            user_message(&ApplicationError::GitHub(GitHubError::Unauthorized)).contains("token")
        );
        assert!(user_message(&ApplicationError::GitHub(GitHubError::Network)).contains("internet"));
        assert!(
            user_message(&ApplicationError::Credentials(CredentialError::Unavailable))
                .contains("keyring")
        );
        assert_eq!(
            user_message(&ApplicationError::EmptyToken(
                devledger_application::ports::EmptyToken
            )),
            "Paste a token first."
        );
        assert_eq!(user_message(&ApplicationError::Cancelled), "Cancelled.");
    }
    #[test]
    fn export_failures_are_explained_in_plain_language() {
        use devledger_application::ports::ExportError;
        use std::io::{Error, ErrorKind};
        let message = |error: ExportError| user_message(&ApplicationError::Export(error));

        assert!(message(ExportError::NotAFolder).contains("not a folder"));
        assert!(message(ExportError::NamesTaken).contains("another folder"));
        assert!(message(ExportError::BackupInvalid).contains("nothing was saved"));
        assert!(
            message(ExportError::Io(Error::from(ErrorKind::PermissionDenied)))
                .contains("isn’t allowed")
        );
        assert!(
            message(ExportError::Io(Error::from(ErrorKind::StorageFull))).contains("enough space")
        );
        assert!(
            message(ExportError::Io(Error::from(ErrorKind::ReadOnlyFilesystem)))
                .contains("read-only")
        );
        let other = message(ExportError::Io(Error::other("secret path /home/x")));
        assert!(other.contains("Nothing was saved"));
        assert!(
            !other.contains("secret"),
            "raw errors never reach the screen"
        );
        assert!(message(ExportError::UnsafePath).contains("Nothing was saved"));
    }
}
