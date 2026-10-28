use super::{CommitId, UpstreamState};
use crate::common::Timestamp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RefKind {
    LocalBranch,
    RemoteBranch,
    Tag,
}

/// A branch or tag, resolved to the commit it points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRef {
    /// Fully qualified, for example `refs/heads/main`.
    pub full_name: String,
    pub kind: RefKind,
    /// The commit the ref points at (annotated tags are peeled).
    pub target: CommitId,
    /// This is the checked-out branch.
    pub is_head: bool,
    /// Meaningful for local branches only.
    pub upstream: UpstreamState,
    pub annotated: bool,
    /// Date and subject of the ref's tip, when Git reported them.
    pub tip_time: Option<Timestamp>,
    pub tip_subject: Option<String>,
}

impl GitRef {
    /// `main`, `origin/main`, `v1.0`.
    #[must_use]
    pub fn short_name(&self) -> &str {
        ["refs/heads/", "refs/remotes/", "refs/tags/"]
            .iter()
            .find_map(|prefix| self.full_name.strip_prefix(prefix))
            .unwrap_or(&self.full_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference(full_name: &str) -> GitRef {
        GitRef {
            full_name: full_name.to_owned(),
            kind: RefKind::LocalBranch,
            target: CommitId::parse(&"a".repeat(40)).unwrap(),
            is_head: false,
            upstream: UpstreamState::NotConfigured,
            annotated: false,
            tip_time: None,
            tip_subject: None,
        }
    }

    #[test]
    fn short_names_drop_the_namespace_prefix() {
        assert_eq!(reference("refs/heads/feature/x").short_name(), "feature/x");
        assert_eq!(
            reference("refs/remotes/origin/main").short_name(),
            "origin/main"
        );
        assert_eq!(reference("refs/tags/v1.0").short_name(), "v1.0");
        assert_eq!(
            reference("refs/other/thing").short_name(),
            "refs/other/thing"
        );
    }
}
