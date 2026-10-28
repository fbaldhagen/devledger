//! [`GitHistory`] for the Git CLI.

use std::ffi::OsString;
use std::path::Path;

use devledger_application::ports::{
    BoxFuture, GitError, GitHistory, GitResult, HistorySelection, LogRequest, ParentChoice,
};
use devledger_domain::git::{
    BranchComparison, CommitDetails, CommitId, CommitSummary, DiffSource, FileChange, FileDiff,
    GitRef, WorkingTreeChanges,
};

use super::cli::GitCli;
use super::history_parse::{
    DETAILS_FORMAT, LOG_FORMAT, REFS_FORMAT, parse_counts, parse_details, parse_log,
    parse_name_status, parse_numstat, parse_refs, parse_unified_diff, parse_working_tree,
};

/// Files listed for one commit before the list is cut.
const MAX_FILES: usize = 3_000;
/// Largest diff read for one file.
const MAX_DIFF_BYTES: usize = 2 * 1024 * 1024;
/// Hard cap on a single page of history, whatever the caller asks for.
const MAX_LOG_LIMIT: usize = 5_000;

impl GitHistory for GitCli {
    fn refs<'a>(&'a self, repo: &'a Path) -> BoxFuture<'a, GitResult<Vec<GitRef>>> {
        Box::pin(async move {
            let format = format!("--format={REFS_FORMAT}");
            let output = self
                .runner
                .run(
                    Some(repo),
                    &[
                        "for-each-ref",
                        &format,
                        "refs/heads",
                        "refs/remotes",
                        "refs/tags",
                    ],
                    &[],
                )
                .await?;
            parse_refs(&output)
        })
    }

    fn log<'a>(
        &'a self,
        repo: &'a Path,
        request: &'a LogRequest,
    ) -> BoxFuture<'a, GitResult<Vec<CommitSummary>>> {
        Box::pin(async move {
            if request.limit == 0 {
                return Ok(Vec::new());
            }
            let result = self.log_once(repo, request).await;
            // HEAD cannot be listed in a repository with no commits yet; fall
            // back to the refs alone rather than failing.
            if let (
                Err(GitError::Failed { .. }),
                HistorySelection::AllRefs { include_head: true },
            ) = (&result, &request.selection)
            {
                let without_head = LogRequest {
                    selection: HistorySelection::AllRefs {
                        include_head: false,
                    },
                    skip: request.skip,
                    limit: request.limit,
                };
                return self.log_once(repo, &without_head).await;
            }
            result
        })
    }

    fn commit_details<'a>(
        &'a self,
        repo: &'a Path,
        id: &'a CommitId,
        parent: ParentChoice,
    ) -> BoxFuture<'a, GitResult<CommitDetails>> {
        Box::pin(async move {
            let format = format!("--format={DETAILS_FORMAT}");
            let shown = self
                .runner
                .run(
                    Some(repo),
                    &["show", "-s", "-z", "--no-color", &format, id.as_str()],
                    &[],
                )
                .await?;
            let raw = parse_details(&shown)?;

            let compared_to = match (parent, raw.parents.as_slice()) {
                (_, []) => None,
                (ParentChoice::First, [first, ..]) => Some(first.clone()),
                (ParentChoice::Nth(n), parents) => {
                    Some(parents.get(n).cloned().ok_or(GitError::InvalidRequest)?)
                }
            };

            let status_args = diff_tree_args(compared_to.as_ref(), id, "--name-status");
            let numstat_args = diff_tree_args(compared_to.as_ref(), id, "--numstat");
            let (statuses, numstat) = tokio::join!(
                self.runner.run(Some(repo), &status_args, &[]),
                self.runner.run(Some(repo), &numstat_args, &[]),
            );
            let statuses = parse_name_status(&statuses?)?;
            let counts = parse_numstat(&numstat?)?;

            let files_truncated = statuses.len() > MAX_FILES;
            let files = statuses
                .into_iter()
                .take(MAX_FILES)
                .map(|(status, path, old_path)| {
                    let (additions, deletions) = counts.get(&path).copied().unwrap_or((None, None));
                    FileChange {
                        path,
                        old_path,
                        status,
                        additions,
                        deletions,
                    }
                })
                .collect();

            Ok(CommitDetails {
                id: raw.id,
                parents: raw.parents,
                author: raw.author,
                committer: raw.committer,
                message: raw.message,
                compared_to,
                files,
                files_truncated,
            })
        })
    }

    fn file_diff<'a>(
        &'a self,
        repo: &'a Path,
        source: &'a DiffSource,
        file: &'a FileChange,
    ) -> BoxFuture<'a, GitResult<FileDiff>> {
        Box::pin(async move {
            // `--no-ext-diff` and `--no-textconv` stop gitattributes-configured
            // programs from running while we read a diff.
            let mut args: Vec<OsString> = Vec::new();
            let common = ["-M", "--no-color", "--no-ext-diff", "--no-textconv", "-U3"];
            match source {
                DiffSource::Commit { id, parent } => {
                    args.extend(["diff-tree", "-p", "--no-commit-id"].map(OsString::from));
                    args.extend(common.map(OsString::from));
                    match parent {
                        Some(parent) => args.push(parent.as_str().into()),
                        None => args.push("--root".into()),
                    }
                    args.push(id.as_str().into());
                }
                DiffSource::Staged => {
                    args.extend(["diff", "--cached"].map(OsString::from));
                    args.extend(common.map(OsString::from));
                }
                DiffSource::Unstaged => {
                    args.push("diff".into());
                    args.extend(common.map(OsString::from));
                }
            }
            args.push("--".into());
            args.push(file.path.as_os_str().to_owned());
            // A rename is only recognised when both ends are in the pathspec.
            if let Some(old) = &file.old_path {
                args.push(old.as_os_str().to_owned());
            }

            let (output, truncated) = self
                .runner
                .run_limited(Some(repo), &args, &[], MAX_DIFF_BYTES)
                .await?;
            Ok(parse_unified_diff(&output, truncated))
        })
    }

    fn working_tree<'a>(&'a self, repo: &'a Path) -> BoxFuture<'a, GitResult<WorkingTreeChanges>> {
        Box::pin(async move {
            let output = self
                .runner
                .run(
                    Some(repo),
                    &[
                        "status",
                        "--porcelain=v2",
                        "-z",
                        "--untracked-files=normal",
                        "--no-renames",
                    ],
                    &[],
                )
                .await?;
            parse_working_tree(&output)
        })
    }

    fn compare<'a>(
        &'a self,
        repo: &'a Path,
        left: &'a str,
        right: &'a str,
    ) -> BoxFuture<'a, GitResult<BranchComparison>> {
        Box::pin(async move {
            require_full_ref(left)?;
            require_full_ref(right)?;
            let range = format!("{left}...{right}");
            let output = self
                .runner
                .run(
                    Some(repo),
                    &[
                        "rev-list",
                        "--left-right",
                        "--count",
                        "--end-of-options",
                        &range,
                    ],
                    &[],
                )
                .await?;
            parse_counts(&output)
        })
    }
}

impl GitCli {
    async fn log_once(&self, repo: &Path, request: &LogRequest) -> GitResult<Vec<CommitSummary>> {
        let mut args: Vec<String> = vec![
            "log".into(),
            "--topo-order".into(),
            "-z".into(),
            "--no-color".into(),
            format!("--format={LOG_FORMAT}"),
            format!("--skip={}", request.skip),
            format!("--max-count={}", request.limit.min(MAX_LOG_LIMIT)),
        ];
        match &request.selection {
            HistorySelection::AllRefs { include_head } => {
                args.extend(
                    ["--branches", "--remotes", "--tags", "--end-of-options"].map(String::from),
                );
                if *include_head {
                    args.push("HEAD".into());
                }
            }
            HistorySelection::Ref(name) => {
                require_full_ref(name)?;
                args.push("--end-of-options".into());
                args.push(name.clone());
            }
        }
        let output = self.runner.run(Some(repo), &args, &[]).await?;
        parse_log(&output)
    }
}

/// `diff-tree` arguments listing a commit's changes against one parent (or
/// against the empty tree for a root commit).
fn diff_tree_args(parent: Option<&CommitId>, id: &CommitId, mode: &str) -> Vec<String> {
    let mut args: Vec<String> = ["diff-tree", "-r", "-z", mode, "-M", "--no-commit-id"]
        .map(String::from)
        .to_vec();
    match parent {
        Some(parent) => args.push(parent.to_string()),
        None => args.push("--root".into()),
    }
    args.push(id.to_string());
    args
}

/// Defence in depth: the application layer validates too, but this adapter
/// must never pass something option-like or ambiguous to Git.
fn require_full_ref(name: &str) -> GitResult<()> {
    if name.starts_with("refs/") && !name.starts_with('-') && !name.contains(['\0', '\n']) {
        Ok(())
    } else {
        Err(GitError::InvalidRequest)
    }
}
