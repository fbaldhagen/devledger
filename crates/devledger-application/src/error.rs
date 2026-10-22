use devledger_domain::projects::ProjectNameError;

/// Convenience alias used by application-layer operations.
pub type ApplicationResult<T> = Result<T, ApplicationError>;

/// Errors surfaced by application use cases.
///
/// Presentation code should map these to user-facing messages; infrastructure
/// details must be wrapped in [`ApplicationError::Unavailable`] rather than
/// leaked as concrete library error types.
#[derive(Debug, thiserror::Error)]
pub enum ApplicationError {
    /// The caller supplied input that violates a domain rule.
    #[error("invalid project name: {0}")]
    InvalidProjectName(#[from] ProjectNameError),

    /// A requested entity does not exist.
    #[error("{entity} not found")]
    NotFound { entity: &'static str },

    /// An external resource (database, Git, network, ...) failed.
    #[error("{resource} is unavailable")]
    Unavailable {
        resource: &'static str,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}
