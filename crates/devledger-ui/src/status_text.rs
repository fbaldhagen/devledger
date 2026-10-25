//! Wording for what Git reported about a checkout (pure; no widgets).
//!
//! Upstream comparisons use the remote-tracking ref *as last fetched*, so the
//! text says so rather than implying the remote was just contacted.

use devledger_application::status::CheckoutObservation;
use devledger_domain::git::{Divergence, HeadState, RepositorySnapshot, UpstreamState};

use crate::text::{count, sentence};

/// What to show for a repository that was read successfully.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub headline: String,
    pub upstream: String,
    pub changes: String,
    /// Operations in progress, shallow history, and similar cautions.
    pub notes: Vec<String>,
    /// Conflicts or an unfinished operation deserve emphasis.
    pub needs_attention: bool,
}

pub fn summarise(snapshot: &RepositorySnapshot) -> Summary {
    let tree = snapshot.working_tree;
    let mut notes = Vec::new();
    if let Some(operation) = snapshot.operation {
        notes.push(operation.label().to_owned());
    }
    if snapshot.is_shallow {
        notes.push("Shallow clone: older history is not available".to_owned());
    }
    Summary {
        headline: headline(&snapshot.head),
        upstream: upstream(&snapshot.upstream),
        changes: changes(tree.staged, tree.unstaged, tree.untracked, tree.conflicted),
        notes,
        needs_attention: tree.conflicted > 0 || snapshot.operation.is_some(),
    }
}

fn headline(head: &HeadState) -> String {
    match head {
        HeadState::Branch { name, commit } => format!("On branch {name} ({})", commit.short()),
        HeadState::Unborn { branch } => format!("On branch {branch} (no commits yet)"),
        HeadState::Detached { commit } => format!("Detached HEAD at {}", commit.short()),
    }
}

fn upstream(state: &UpstreamState) -> String {
    const AS_FETCHED: &str = "as of the last fetch";
    match (state, state.divergence()) {
        (UpstreamState::NotConfigured, _) => "No upstream branch configured".to_owned(),
        (UpstreamState::Gone { name }, _) => {
            format!("Upstream {name} no longer exists ({AS_FETCHED})")
        }
        (UpstreamState::Tracking { name, .. }, Some(Divergence::InSync)) => {
            format!("Up to date with {name} ({AS_FETCHED})")
        }
        (UpstreamState::Tracking { name, .. }, Some(Divergence::Ahead(n))) => {
            format!("{} ahead of {name} ({AS_FETCHED})", count(n, "commit"))
        }
        (UpstreamState::Tracking { name, .. }, Some(Divergence::Behind(n))) => {
            format!("{} behind {name} ({AS_FETCHED})", count(n, "commit"))
        }
        (UpstreamState::Tracking { name, .. }, Some(Divergence::Diverged { ahead, behind })) => {
            format!("Diverged from {name}: {ahead} ahead, {behind} behind ({AS_FETCHED})")
        }
        (UpstreamState::Tracking { name, .. }, None) => format!("Tracking {name}"),
    }
}

fn changes(staged: u32, unstaged: u32, untracked: u32, conflicted: u32) -> String {
    let parts: Vec<String> = [
        (staged, "staged"),
        (unstaged, "unstaged"),
        (untracked, "untracked"),
        (conflicted, "conflicted"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, label)| format!("{n} {label}"))
    .collect();
    if parts.is_empty() {
        "Working tree clean".to_owned()
    } else {
        parts.join(" · ")
    }
}

/// Explains an observation that is not a successful reading.
pub fn problem_message(observation: &CheckoutObservation) -> Option<String> {
    match observation {
        CheckoutObservation::Snapshot(_) => None,
        CheckoutObservation::PathMissing => {
            Some("Folder not found. It may have been moved or deleted.".to_owned())
        }
        CheckoutObservation::NotARepository => {
            Some("This folder is no longer a Git repository.".to_owned())
        }
        CheckoutObservation::Inaccessible => Some("DevLedger cannot read this folder.".to_owned()),
        CheckoutObservation::GitFailed(error) => Some(sentence(&error.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use devledger_application::ports::GitError;
    use devledger_domain::git::{CommitId, InProgressOperation, WorkingTreeStatus};

    use super::*;

    fn snapshot() -> RepositorySnapshot {
        RepositorySnapshot {
            root: PathBuf::from("/r"),
            head: HeadState::Branch {
                name: "main".into(),
                commit: CommitId::parse(&format!("abcdef1{}", "0".repeat(33))).unwrap(),
            },
            upstream: UpstreamState::NotConfigured,
            working_tree: WorkingTreeStatus::default(),
            operation: None,
            remotes: vec![],
            is_shallow: false,
        }
    }

    fn tracking(ahead: u32, behind: u32) -> UpstreamState {
        UpstreamState::Tracking {
            name: "origin/main".into(),
            ahead,
            behind,
        }
    }

    #[test]
    fn describes_every_head_state() {
        assert_eq!(summarise(&snapshot()).headline, "On branch main (abcdef1)");

        let mut unborn = snapshot();
        unborn.head = HeadState::Unborn {
            branch: "main".into(),
        };
        assert_eq!(
            summarise(&unborn).headline,
            "On branch main (no commits yet)"
        );

        let mut detached = snapshot();
        detached.head = HeadState::Detached {
            commit: CommitId::parse(&"1".repeat(40)).unwrap(),
        };
        assert_eq!(summarise(&detached).headline, "Detached HEAD at 1111111");
    }

    #[test]
    fn upstream_text_covers_each_relationship_and_admits_staleness() {
        let text = |state| {
            let mut s = snapshot();
            s.upstream = state;
            summarise(&s).upstream
        };
        assert_eq!(
            text(UpstreamState::NotConfigured),
            "No upstream branch configured"
        );
        assert_eq!(
            text(tracking(0, 0)),
            "Up to date with origin/main (as of the last fetch)"
        );
        assert_eq!(
            text(tracking(1, 0)),
            "1 commit ahead of origin/main (as of the last fetch)"
        );
        assert_eq!(
            text(tracking(0, 3)),
            "3 commits behind origin/main (as of the last fetch)"
        );
        assert_eq!(
            text(tracking(2, 5)),
            "Diverged from origin/main: 2 ahead, 5 behind (as of the last fetch)"
        );
        assert!(
            text(UpstreamState::Gone {
                name: "origin/x".into()
            })
            .contains("no longer exists")
        );
    }

    #[test]
    fn changes_keep_each_kind_separate() {
        let mut s = snapshot();
        assert_eq!(summarise(&s).changes, "Working tree clean");

        s.working_tree = WorkingTreeStatus {
            staged: 1,
            unstaged: 2,
            untracked: 0,
            conflicted: 3,
        };
        let summary = summarise(&s);
        assert_eq!(summary.changes, "1 staged · 2 unstaged · 3 conflicted");
        assert!(summary.needs_attention);
    }

    #[test]
    fn unfinished_operations_and_shallow_clones_become_notes() {
        let mut s = snapshot();
        s.operation = Some(InProgressOperation::Rebase);
        s.is_shallow = true;
        let summary = summarise(&s);
        assert_eq!(summary.notes.len(), 2);
        assert_eq!(summary.notes[0], "Rebase in progress");
        assert!(summary.needs_attention);
        assert!(!summarise(&snapshot()).needs_attention);
    }

    #[test]
    fn problems_have_plain_explanations() {
        assert_eq!(
            problem_message(&CheckoutObservation::Snapshot(Box::new(snapshot()))),
            None
        );
        assert!(
            problem_message(&CheckoutObservation::PathMissing)
                .unwrap()
                .contains("moved")
        );
        assert!(problem_message(&CheckoutObservation::NotARepository).is_some());
        assert!(problem_message(&CheckoutObservation::Inaccessible).is_some());
        assert_eq!(
            problem_message(&CheckoutObservation::GitFailed(GitError::TimedOut)).unwrap(),
            "Git took too long to respond."
        );
    }
}
