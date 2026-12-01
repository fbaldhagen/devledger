use std::str::FromStr;

use crate::common::UnknownVariant;

/// Where a decision stands.
///
/// Any status can follow any other: people change their minds, and an ADR
/// that was deprecated may be accepted again. The only rule that ties status
/// to other data is that naming a replacement requires `Superseded`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DecisionStatus {
    /// Under discussion; not yet in force.
    #[default]
    Proposed,
    Accepted,
    /// Replaced by another decision.
    Superseded,
    /// No longer recommended, and not replaced by a specific decision.
    Deprecated,
}

impl DecisionStatus {
    pub const ALL: [Self; 4] = [
        Self::Proposed,
        Self::Accepted,
        Self::Superseded,
        Self::Deprecated,
    ];

    /// Stable text for persistence.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Accepted => "accepted",
            Self::Superseded => "superseded",
            Self::Deprecated => "deprecated",
        }
    }
}

impl FromStr for DecisionStatus {
    type Err = UnknownVariant;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "proposed" => Ok(Self::Proposed),
            "accepted" => Ok(Self::Accepted),
            "superseded" => Ok(Self::Superseded),
            "deprecated" => Ok(Self::Deprecated),
            _ => Err(UnknownVariant {
                kind: "decision status",
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_status_round_trips_through_text() {
        for status in DecisionStatus::ALL {
            assert_eq!(status.as_str().parse(), Ok(status));
        }
        assert!("rejected".parse::<DecisionStatus>().is_err());
        assert_eq!(DecisionStatus::default(), DecisionStatus::Proposed);
    }
}
