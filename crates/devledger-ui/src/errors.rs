//! Translating application errors into messages for people.

use devledger_application::ApplicationError;
use devledger_domain::common::NameError;
use devledger_domain::common::PathError;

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
        ApplicationError::Git(error) => error.to_string(),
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

/// Capitalises the first letter and ends with a full stop.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out: String = first.to_uppercase().collect();
    out.push_str(chars.as_str());
    if !out.ends_with('.') {
        out.push('.');
    }
    out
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
    fn sentence_handles_edge_cases() {
        assert_eq!(sentence(""), "");
        assert_eq!(sentence("already done."), "Already done.");
        assert_eq!(sentence("élan"), "Élan.");
    }
}
