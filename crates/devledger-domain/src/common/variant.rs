/// Raised when text does not name a known variant of a closed set (for
/// example a provider or visibility read back from storage).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("unknown {kind}")]
pub struct UnknownVariant {
    pub kind: &'static str,
}
