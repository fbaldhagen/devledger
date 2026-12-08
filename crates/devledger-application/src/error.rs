use devledger_domain::common::NameError;
use devledger_domain::common::PathError;

use crate::ports::{CredentialError, EmptyToken, ExportError, GitError, GitHubError, StoreError};

/// Convenience alias used by application-layer operations.
pub type ApplicationResult<T> = Result<T, ApplicationError>;

/// Errors surfaced by application use cases.
///
/// Presentation code should map these to user-facing messages; infrastructure
/// details are wrapped in [`ApplicationError::Unavailable`] rather than leaked
/// as concrete library error types.
#[derive(Debug, thiserror::Error)]
pub enum ApplicationError {
    /// The caller supplied a name that violates a domain rule.
    #[error("invalid name: {0}")]
    InvalidName(#[from] NameError),

    /// The caller supplied a path that cannot be used.
    #[error("invalid path: {0}")]
    InvalidPath(#[from] PathError),

    /// A journal entry breaks a domain rule.
    #[error("invalid journal entry: {0}")]
    Journal(#[from] devledger_domain::journal::JournalError),

    /// A decision record breaks a domain rule.
    #[error("invalid decision: {0}")]
    Decision(#[from] devledger_domain::decisions::DecisionError),

    /// A next action breaks a domain rule.
    #[error("invalid next action: {0}")]
    NextAction(#[from] devledger_domain::next_actions::NextActionError),

    /// A board, column or task breaks a rule.
    #[error("invalid board change: {0}")]
    Kanban(#[from] devledger_domain::kanban::KanbanError),

    /// An export or a backup could not be written.
    #[error(transparent)]
    Export(#[from] ExportError),

    /// GitHub could not do what was asked.
    #[error(transparent)]
    GitHub(#[from] GitHubError),

    /// The system keyring could not be used.
    #[error(transparent)]
    Credentials(#[from] CredentialError),

    /// The person pasted something that cannot be a token.
    #[error("the token is empty")]
    EmptyToken(#[from] EmptyToken),

    /// The person cancelled an operation.
    #[error("cancelled")]
    Cancelled,

    /// Git could not do what was asked.
    #[error(transparent)]
    Git(#[from] GitError),

    /// A requested entity does not exist.
    #[error("{entity} not found")]
    NotFound { entity: &'static str },

    /// The operation conflicts with existing data.
    #[error("{reason}")]
    Conflict { reason: &'static str },

    /// An external resource (database, Git, network, ...) failed.
    #[error("{resource} is unavailable")]
    Unavailable {
        resource: &'static str,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

impl From<StoreError> for ApplicationError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::NotFound { entity } => Self::NotFound { entity },
            StoreError::Conflict { reason } => Self::Conflict { reason },
            StoreError::Backend(source) => Self::Unavailable {
                resource: "storage",
                source,
            },
        }
    }
}
