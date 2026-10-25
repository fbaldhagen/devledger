/// Counts of changed paths, kept separate on purpose: an uncommitted change is
/// not an unpushed commit, and neither implies divergence.
///
/// A path with both staged and unstaged edits counts in both fields.
/// Untracked directories are reported by Git as one entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorkingTreeStatus {
    pub staged: u32,
    pub unstaged: u32,
    pub untracked: u32,
    pub conflicted: u32,
}

impl WorkingTreeStatus {
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.staged == 0 && self.unstaged == 0 && self.untracked == 0 && self.conflicted == 0
    }
}

/// How a branch relates to its configured upstream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpstreamState {
    /// The branch has no upstream configured (or HEAD is detached).
    NotConfigured,
    /// An upstream is configured but its remote-tracking ref no longer exists.
    Gone { name: String },
    /// Commit counts relative to the remote-tracking ref as last fetched.
    Tracking {
        name: String,
        ahead: u32,
        behind: u32,
    },
}

/// Summary of ahead/behind counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Divergence {
    InSync,
    Ahead(u32),
    Behind(u32),
    Diverged { ahead: u32, behind: u32 },
}

impl UpstreamState {
    /// `None` when the relationship is unknown (no or missing upstream).
    #[must_use]
    pub const fn divergence(&self) -> Option<Divergence> {
        match *self {
            Self::Tracking {
                ahead: 0,
                behind: 0,
                ..
            } => Some(Divergence::InSync),
            Self::Tracking {
                ahead, behind: 0, ..
            } => Some(Divergence::Ahead(ahead)),
            Self::Tracking {
                ahead: 0, behind, ..
            } => Some(Divergence::Behind(behind)),
            Self::Tracking { ahead, behind, .. } => Some(Divergence::Diverged { ahead, behind }),
            Self::NotConfigured | Self::Gone { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracking(ahead: u32, behind: u32) -> UpstreamState {
        UpstreamState::Tracking {
            name: "origin/main".to_owned(),
            ahead,
            behind,
        }
    }

    #[test]
    fn divergence_covers_every_combination() {
        assert_eq!(tracking(0, 0).divergence(), Some(Divergence::InSync));
        assert_eq!(tracking(2, 0).divergence(), Some(Divergence::Ahead(2)));
        assert_eq!(tracking(0, 3).divergence(), Some(Divergence::Behind(3)));
        assert_eq!(
            tracking(1, 4).divergence(),
            Some(Divergence::Diverged {
                ahead: 1,
                behind: 4
            })
        );
    }

    #[test]
    fn unknown_relationships_have_no_divergence() {
        assert_eq!(UpstreamState::NotConfigured.divergence(), None);
        assert_eq!(
            UpstreamState::Gone {
                name: "origin/x".into()
            }
            .divergence(),
            None
        );
    }

    #[test]
    fn clean_means_every_counter_is_zero() {
        assert!(WorkingTreeStatus::default().is_clean());
        assert!(
            !WorkingTreeStatus {
                untracked: 1,
                ..Default::default()
            }
            .is_clean()
        );
        assert!(
            !WorkingTreeStatus {
                conflicted: 1,
                ..Default::default()
            }
            .is_clean()
        );
    }
}
