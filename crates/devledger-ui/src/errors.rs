//! Translating application errors into messages for people.

use std::time::Duration;

use devledger_application::ApplicationError;
use devledger_application::ports::{CredentialError, GitHubError};
use devledger_domain::common::NameError;
use devledger_domain::common::PathError;

use crate::text::sentence;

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
}
