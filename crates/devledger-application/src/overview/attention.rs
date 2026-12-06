//! Which readings of a checkout deserve a person's attention.
//!
//! Pure rules over what Git reported. They never merge distinct states into
//! one flag (spec §3.3): an uncommitted change is not an unpushed commit, and
//! neither means the branch has diverged. Ahead/behind counts are relative to
//! the remote-tracking ref *as last fetched*; the wording that says so lives
//! in the presentation layer.

use devledger_domain::git::{Divergence, HeadState, InProgressOperation, UpstreamState};

use crate::status::CheckoutObservation;

/// How urgently something wants a look. Ordered: later is more urgent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Worth knowing, nothing is wrong (a branch with no upstream).
    Notice,
    /// Work that is unfinished or out of step with its upstream.
    Attention,
    /// DevLedger could not read the checkout, or Git is mid-way through
    /// something that needs a person.
    Problem,
}

/// One reason a checkout is listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Concern {
    /// Missing folder, not a repository, unreadable, or Git failed.
    Unreadable,
    Conflicts {
        files: u32,
    },
    OperationInProgress(InProgressOperation),
    Diverged {
        ahead: u32,
        behind: u32,
    },
    Behind(u32),
    Ahead(u32),
    /// Changes not yet committed. Counts are per kind, never summed.
    Uncommitted {
        staged: u32,
        unstaged: u32,
        untracked: u32,
    },
    /// An upstream is configured but its remote-tracking ref is gone.
    UpstreamGone,
    DetachedHead,
    /// A branch with commits and no upstream. `has_remote` tells a local-only
    /// repository (no remote at all) from one that simply is not tracking.
    NoUpstream {
        has_remote: bool,
    },
}

impl Concern {
    #[must_use]
    pub const fn severity(self) -> Severity {
        match self {
            Self::Unreadable | Self::Conflicts { .. } | Self::OperationInProgress(_) => {
                Severity::Problem
            }
            Self::Diverged { .. }
            | Self::Behind(_)
            | Self::Ahead(_)
            | Self::Uncommitted { .. }
            | Self::UpstreamGone
            | Self::DetachedHead => Severity::Attention,
            Self::NoUpstream { .. } => Severity::Notice,
        }
    }
}

/// The reasons `observation` deserves attention, most urgent first; empty when
/// there are none. Reasons of equal urgency keep a fixed order.
#[must_use]
pub fn concerns(observation: &CheckoutObservation) -> Vec<Concern> {
    let CheckoutObservation::Snapshot(snapshot) = observation else {
        return vec![Concern::Unreadable];
    };
    let mut found = Vec::new();

    let tree = snapshot.working_tree;
    if tree.conflicted > 0 {
        found.push(Concern::Conflicts {
            files: tree.conflicted,
        });
    }
    if let Some(operation) = snapshot.operation {
        found.push(Concern::OperationInProgress(operation));
    }
    if tree.staged > 0 || tree.unstaged > 0 || tree.untracked > 0 {
        found.push(Concern::Uncommitted {
            staged: tree.staged,
            unstaged: tree.unstaged,
            untracked: tree.untracked,
        });
    }

    match &snapshot.head {
        HeadState::Detached { .. } => found.push(Concern::DetachedHead),
        // Nothing to track yet in a repository with no commits.
        HeadState::Unborn { .. } => {}
        HeadState::Branch { .. } => match &snapshot.upstream {
            UpstreamState::NotConfigured => found.push(Concern::NoUpstream {
                has_remote: !snapshot.remotes.is_empty(),
            }),
            UpstreamState::Gone { .. } => found.push(Concern::UpstreamGone),
            tracking @ UpstreamState::Tracking { .. } => match tracking.divergence() {
                Some(Divergence::Ahead(n)) => found.push(Concern::Ahead(n)),
                Some(Divergence::Behind(n)) => found.push(Concern::Behind(n)),
                Some(Divergence::Diverged { ahead, behind }) => {
                    found.push(Concern::Diverged { ahead, behind });
                }
                Some(Divergence::InSync) | None => {}
            },
        },
    }

    // Stable: equal severities keep the order they were found in.
    found.sort_by_key(|concern| std::cmp::Reverse(concern.severity()));
    found
}
