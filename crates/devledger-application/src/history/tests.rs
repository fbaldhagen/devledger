use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use devledger_domain::common::Timestamp;
use devledger_domain::git::{CommitId, CommitSummary};

use super::service::is_valid_ref_name;
use super::*;
use crate::error::ApplicationError;
use crate::ports::{GitError, HistorySelection};
use crate::testing::FakeHistory;

fn commit(n: usize) -> CommitSummary {
    CommitSummary {
        id: CommitId::parse(&format!("{n:040x}")).unwrap(),
        parents: vec![],
        author_name: "a".into(),
        authored_at: Timestamp::from_unix_millis(0),
        committed_at: Timestamp::from_unix_millis(0),
        subject: n.to_string(),
    }
}

fn service(history: &Arc<FakeHistory>) -> HistoryService {
    HistoryService::new(history.clone())
}

fn repo() -> PathBuf {
    PathBuf::from("/repo")
}

#[tokio::test]
async fn pages_ask_for_one_extra_commit_to_detect_more() {
    let history = Arc::new(FakeHistory::with_commits(
        (0..=PAGE_SIZE).map(commit).collect(),
    ));

    let page = service(&history)
        .page(
            &repo(),
            HistorySelection::AllRefs { include_head: true },
            0,
            PAGE_SIZE,
        )
        .await
        .unwrap();

    assert_eq!(page.commits.len(), PAGE_SIZE);
    assert!(page.has_more);
    let request = history.last_request().unwrap();
    assert_eq!((request.skip, request.limit), (0, PAGE_SIZE + 1));
}

#[tokio::test]
async fn the_last_page_reports_no_more() {
    let history = Arc::new(FakeHistory::with_commits((0..10).map(commit).collect()));

    let page = service(&history)
        .page(
            &repo(),
            HistorySelection::AllRefs {
                include_head: false,
            },
            0,
            PAGE_SIZE,
        )
        .await
        .unwrap();

    assert_eq!(page.commits.len(), 10);
    assert!(!page.has_more);
}

#[tokio::test]
async fn skip_is_passed_through_for_later_pages() {
    let history = Arc::new(FakeHistory::with_commits((0..1200).map(commit).collect()));
    let service = service(&history);
    let selection = HistorySelection::AllRefs {
        include_head: false,
    };

    let first = service
        .page(&repo(), selection.clone(), 0, PAGE_SIZE)
        .await
        .unwrap();
    let second = service
        .page(&repo(), selection.clone(), first.commits.len(), PAGE_SIZE)
        .await
        .unwrap();
    let third = service
        .page(&repo(), selection, 2 * PAGE_SIZE, PAGE_SIZE)
        .await
        .unwrap();

    assert_eq!(second.commits[0].subject, "500");
    assert_eq!(third.commits.len(), 200);
    assert!(!third.has_more);
}

#[tokio::test]
async fn only_fully_qualified_safe_refs_are_accepted() {
    for good in [
        "refs/heads/main",
        "refs/remotes/origin/feature/x",
        "refs/tags/v1.0",
    ] {
        assert!(is_valid_ref_name(good), "{good}");
    }
    for bad in [
        "main",
        "--output=/tmp/x",
        "refs/heads/a..b",
        "refs/heads/x y",
        "refs/heads/x@{1}",
        "refs/heads/x~1",
        "refs/heads/x^",
        "refs/heads/x\n",
        "",
    ] {
        assert!(!is_valid_ref_name(bad), "{bad:?}");
    }
}

#[tokio::test]
async fn invalid_refs_never_reach_git() {
    let history = Arc::new(FakeHistory::default());
    let service = service(&history);

    let page = service
        .page(
            &repo(),
            HistorySelection::Ref("--output=/tmp/pwned".into()),
            0,
            PAGE_SIZE,
        )
        .await;
    let compare = service
        .compare(&repo(), "refs/heads/main", "origin/main")
        .await;

    assert!(matches!(
        page,
        Err(ApplicationError::Git(GitError::InvalidRequest))
    ));
    assert!(matches!(
        compare,
        Err(ApplicationError::Git(GitError::InvalidRequest))
    ));
    assert_eq!(history.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn git_failures_surface_as_application_errors() {
    let history = Arc::new(FakeHistory::failing(GitError::TimedOut));
    let result = service(&history).refs(Path::new("/repo")).await;
    assert!(matches!(
        result,
        Err(ApplicationError::Git(GitError::TimedOut))
    ));
}

#[tokio::test]
async fn requested_sizes_are_clamped_to_sane_bounds() {
    let history = Arc::new(FakeHistory::with_commits((0..10).map(commit).collect()));
    let service = service(&history);
    let selection = HistorySelection::AllRefs {
        include_head: false,
    };

    service
        .page(&repo(), selection.clone(), 0, 0)
        .await
        .unwrap();
    assert_eq!(
        history.last_request().unwrap().limit,
        2,
        "at least one commit (+1 probe)"
    );

    service
        .page(&repo(), selection, 0, usize::MAX)
        .await
        .unwrap();
    assert_eq!(history.last_request().unwrap().limit, MAX_PAGE_SIZE + 1);
}

mod page_sizer {
    use std::time::Duration;

    use super::super::{MAX_PAGE_SIZE, PAGE_SIZE, PageSizer};

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn starts_small_and_stays_small_while_git_is_fast() {
        let mut sizer = PageSizer::new();
        assert_eq!(sizer.limit(), PAGE_SIZE);
        sizer.record(ms(12));
        sizer.record(ms(30));
        assert_eq!(sizer.limit(), PAGE_SIZE);
    }

    #[test]
    fn grows_when_pages_are_slow_up_to_the_cap() {
        let mut sizer = PageSizer::new();
        sizer.record(ms(800));
        assert_eq!(sizer.limit(), PAGE_SIZE * 4);
        sizer.record(ms(800));
        sizer.record(ms(800));
        assert_eq!(sizer.limit(), MAX_PAGE_SIZE);
    }

    #[test]
    fn shrinks_back_when_git_speeds_up() {
        let mut sizer = PageSizer::new();
        sizer.record(ms(900));
        sizer.record(ms(900));
        assert!(sizer.limit() > PAGE_SIZE);
        for _ in 0..5 {
            sizer.record(ms(20));
        }
        assert_eq!(sizer.limit(), PAGE_SIZE);
    }

    #[test]
    fn middling_times_leave_the_size_alone() {
        let mut sizer = PageSizer::new();
        sizer.record(ms(900));
        let grown = sizer.limit();
        sizer.record(ms(100));
        assert_eq!(sizer.limit(), grown);
    }
}
