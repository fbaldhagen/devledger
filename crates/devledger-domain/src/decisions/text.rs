use std::fmt;

/// The five Markdown texts of a decision, in the order they are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextField {
    /// The situation and the problem being solved.
    Context,
    /// What was decided.
    Decision,
    /// Why this was decided.
    Rationale,
    /// What else was considered.
    Alternatives,
    /// What follows from the decision, good and bad.
    Consequences,
}

impl TextField {
    pub const ALL: [Self; 5] = [
        Self::Context,
        Self::Decision,
        Self::Rationale,
        Self::Alternatives,
        Self::Consequences,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Context => "context",
            Self::Decision => "decision",
            Self::Rationale => "rationale",
            Self::Alternatives => "alternatives",
            Self::Consequences => "consequences",
        }
    }
}

impl fmt::Display for TextField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
