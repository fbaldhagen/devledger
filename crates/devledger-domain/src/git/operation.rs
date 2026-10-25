/// A multi-step Git operation that is currently paused or unfinished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InProgressOperation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
    Bisect,
}

impl InProgressOperation {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Merge => "Merge in progress",
            Self::Rebase => "Rebase in progress",
            Self::CherryPick => "Cherry-pick in progress",
            Self::Revert => "Revert in progress",
            Self::Bisect => "Bisect in progress",
        }
    }
}
