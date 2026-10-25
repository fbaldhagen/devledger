//! Running repository discovery from the UI.
//!
//! One controller is shared by every view that offers a "Scan" button, so
//! only one scan runs at a time and all views show the same state.

use std::cell::RefCell;
use std::rc::Rc;

use devledger_application::cancel::CancelToken;
use devledger_application::discovery::{DiscoveryIssue, DiscoveryIssueKind, DiscoveryReport};
use devledger_application::ports::ScanIssueKind;

use crate::context::UiContext;
use crate::errors::user_message;
use crate::text::{count, sentence};

/// How the latest scan ended.
#[derive(Debug, Clone)]
pub enum ScanOutcome {
    Done(DiscoveryReport),
    Failed(String),
}

#[derive(Debug, Clone, Default)]
pub enum ScanState {
    #[default]
    Idle,
    Running,
    Finished(ScanOutcome),
}

type Listener = Rc<dyn Fn(&ScanState)>;

/// Starts, cancels and reports on repository scans.
#[derive(Clone)]
pub struct ScanController {
    inner: Rc<Inner>,
}

struct Inner {
    ctx: UiContext,
    state: RefCell<ScanState>,
    cancel: RefCell<Option<CancelToken>>,
    listeners: RefCell<Vec<Listener>>,
}

impl std::fmt::Debug for ScanController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScanController").finish_non_exhaustive()
    }
}

impl ScanController {
    #[must_use]
    pub fn new(ctx: UiContext) -> Self {
        Self {
            inner: Rc::new(Inner {
                ctx,
                state: RefCell::default(),
                cancel: RefCell::new(None),
                listeners: RefCell::new(Vec::new()),
            }),
        }
    }

    /// Calls `listener` now with the current state, and again on every change.
    pub fn subscribe(&self, listener: impl Fn(&ScanState) + 'static) {
        let listener: Listener = Rc::new(listener);
        listener(&self.inner.state.borrow());
        self.inner.listeners.borrow_mut().push(listener);
    }

    #[must_use]
    pub fn is_running(&self) -> bool {
        matches!(*self.inner.state.borrow(), ScanState::Running)
    }

    /// Starts a scan unless one is already running.
    pub fn start(&self) {
        if self.is_running() {
            return;
        }
        let token = CancelToken::new();
        *self.inner.cancel.borrow_mut() = Some(token.clone());
        self.set(&ScanState::Running);

        let this = self.clone();
        self.inner.ctx.run(
            move |services| async move { services.discovery.scan_and_register(token).await },
            move |result| {
                this.inner.cancel.borrow_mut().take();
                let outcome = match result {
                    Ok(report) => ScanOutcome::Done(report),
                    Err(error) => ScanOutcome::Failed(user_message(&error)),
                };
                this.set(&ScanState::Finished(outcome));
            },
        );
    }

    /// Asks a running scan to stop. Repositories already registered stay.
    pub fn cancel(&self) {
        if let Some(token) = self.inner.cancel.borrow().as_ref() {
            token.cancel();
        }
    }

    fn set(&self, state: &ScanState) {
        state.clone_into(&mut self.inner.state.borrow_mut());
        // Copy the list so a listener may subscribe or trigger changes.
        let listeners: Vec<Listener> = self.inner.listeners.borrow().clone();
        for listener in listeners {
            listener(state);
        }
    }
}

/// One-line result of a scan.
#[must_use]
pub fn summary_line(report: &DiscoveryReport) -> String {
    if report.roots_scanned == 0 {
        return "No folders to scan. Add a folder in Settings first.".to_owned();
    }
    let added = report.added.len();
    let mut line = if report.cancelled {
        format!("Scan cancelled. {added} added before stopping")
    } else {
        format!(
            "Scan finished: {added} new, {} already known",
            report.already_known
        )
    };
    if !report.issues.is_empty() {
        let n = u32::try_from(report.issues.len()).unwrap_or(u32::MAX);
        line.push_str(", ");
        line.push_str(&count(n, "problem"));
    }
    if report.truncated {
        line.push_str(". Stopped early because a folder was very large");
    }
    line.push('.');
    line
}

/// One line describing a problem with a path.
#[must_use]
pub fn issue_message(issue: &DiscoveryIssue) -> String {
    let path = issue.path.to_string_lossy();
    let reason = match &issue.kind {
        DiscoveryIssueKind::Scan(ScanIssueKind::RootMissing) => "folder not found".to_owned(),
        DiscoveryIssueKind::Scan(ScanIssueKind::NotADirectory) => "not a folder".to_owned(),
        DiscoveryIssueKind::Scan(ScanIssueKind::PermissionDenied) => "permission denied".to_owned(),
        DiscoveryIssueKind::Scan(ScanIssueKind::Other) => "could not be read".to_owned(),
        DiscoveryIssueKind::Git(error) => sentence(&error.to_string())
            .trim_end_matches('.')
            .to_lowercase(),
        DiscoveryIssueKind::Storage => "could not be saved".to_owned(),
    };
    format!("{path}: {reason}")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use devledger_application::ports::GitError;

    use super::*;

    fn issue(kind: DiscoveryIssueKind) -> DiscoveryIssue {
        DiscoveryIssue {
            path: PathBuf::from("/work/x"),
            kind,
        }
    }

    #[test]
    fn without_roots_the_user_is_told_what_to_do() {
        assert!(summary_line(&DiscoveryReport::default()).contains("Add a folder"));
    }

    #[test]
    fn summarises_results_problems_and_truncation() {
        let report = DiscoveryReport {
            roots_scanned: 2,
            already_known: 5,
            issues: vec![issue(DiscoveryIssueKind::Storage)],
            truncated: true,
            ..DiscoveryReport::default()
        };
        assert_eq!(
            summary_line(&report),
            "Scan finished: 0 new, 5 already known, 1 problem. Stopped early because a folder was very large."
        );
    }

    #[test]
    fn a_cancelled_scan_says_so() {
        let report = DiscoveryReport {
            roots_scanned: 1,
            cancelled: true,
            ..DiscoveryReport::default()
        };
        assert!(summary_line(&report).starts_with("Scan cancelled."));
    }

    #[test]
    fn issues_name_the_path_and_the_reason() {
        assert_eq!(
            issue_message(&issue(DiscoveryIssueKind::Scan(
                ScanIssueKind::PermissionDenied
            ))),
            "/work/x: permission denied"
        );
        assert_eq!(
            issue_message(&issue(DiscoveryIssueKind::Git(GitError::UnsafeRepository))),
            "/work/x: git refuses to read this repository because it belongs to another user"
        );
    }
}
