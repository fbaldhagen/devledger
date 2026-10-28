//! Pure parsers for the output of Git's history commands.

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;
use std::path::PathBuf;

use devledger_application::ports::{GitError, GitResult};
use devledger_domain::common::Timestamp;
use devledger_domain::git::{
    BranchComparison, ChangeStatus, CommitId, CommitSummary, DiffLine, DiffLineKind, EntryKind,
    FileDiff, GitRef, Hunk, RefKind, Signature, UpstreamState, WorkingTreeChanges,
    WorkingTreeEntry,
};

const UNIT: u8 = 0x1f;

/// `for-each-ref --format` used with [`parse_refs`]. Fields are NUL-separated,
/// records newline-separated (ref names and subjects cannot contain newlines).
pub(super) const REFS_FORMAT: &str = "%(refname)%00%(objectname)%00%(objecttype)%00\
%(*objectname)%00%(*objecttype)%00%(HEAD)%00%(upstream:short)%00%(upstream:track,nobracket)%00\
%(creatordate:unix)%00%(contents:subject)";

/// `log --format` used with [`parse_log`]; commits are NUL-separated (`-z`).
pub(super) const LOG_FORMAT: &str = "tformat:%H%x1f%P%x1f%an%x1f%at%x1f%ct%x1f%s";

/// `show --format` used with [`parse_details`].
pub(super) const DETAILS_FORMAT: &str =
    "tformat:%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%cn%x1f%ce%x1f%ct%x1f%B";

fn path(bytes: &[u8]) -> PathBuf {
    PathBuf::from(OsString::from_vec(bytes.to_vec()))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn seconds(bytes: &[u8]) -> GitResult<Timestamp> {
    let value: i64 = std::str::from_utf8(bytes)
        .ok()
        .and_then(|t| t.trim().parse().ok())
        .ok_or(GitError::InvalidOutput)?;
    Ok(Timestamp::from_unix_millis(value.saturating_mul(1000)))
}

fn commit_id(bytes: &[u8]) -> GitResult<CommitId> {
    CommitId::parse(&text(bytes)).map_err(|_| GitError::InvalidOutput)
}

fn parents(bytes: &[u8]) -> GitResult<Vec<CommitId>> {
    text(bytes)
        .split_whitespace()
        .map(|p| CommitId::parse(p).map_err(|_| GitError::InvalidOutput))
        .collect()
}

// ---------------------------------------------------------------- refs

pub(super) fn parse_refs(output: &[u8]) -> GitResult<Vec<GitRef>> {
    let mut refs = Vec::new();
    for line in output.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        let fields: Vec<&[u8]> = line.split(|&b| b == 0).collect();
        let [
            name,
            object,
            object_type,
            peeled,
            peeled_type,
            head,
            upstream,
            track,
            created,
            subject,
        ] = fields.as_slice()
        else {
            return Err(GitError::InvalidOutput);
        };
        let full_name = text(name);
        let kind = if full_name.starts_with("refs/heads/") {
            RefKind::LocalBranch
        } else if full_name.starts_with("refs/remotes/") {
            RefKind::RemoteBranch
        } else if full_name.starts_with("refs/tags/") {
            RefKind::Tag
        } else {
            continue;
        };
        // `origin/HEAD` is an alias for another branch, not a branch itself.
        if kind == RefKind::RemoteBranch && full_name.ends_with("/HEAD") {
            continue;
        }

        // Annotated tags are peeled to the commit they name; refs to other
        // kinds of objects (trees, blobs) are not part of the commit graph.
        let annotated = *object_type == b"tag";
        let target = match (*object_type, *peeled_type) {
            (b"commit", _) => commit_id(object)?,
            (b"tag", b"commit") => commit_id(peeled)?,
            _ => continue,
        };

        let upstream = if upstream.is_empty() {
            UpstreamState::NotConfigured
        } else {
            parse_track(&text(upstream), &text(track))
        };

        refs.push(GitRef {
            full_name,
            kind,
            target,
            is_head: *head == b"*",
            upstream,
            annotated,
            tip_time: seconds(created).ok(),
            tip_subject: Some(text(subject)).filter(|s| !s.is_empty()),
        });
    }
    refs.sort_by(|a, b| {
        (kind_rank(a.kind), a.full_name.to_lowercase())
            .cmp(&(kind_rank(b.kind), b.full_name.to_lowercase()))
    });
    Ok(refs)
}

fn kind_rank(kind: RefKind) -> u8 {
    match kind {
        RefKind::LocalBranch => 0,
        RefKind::RemoteBranch => 1,
        RefKind::Tag => 2,
    }
}

/// `track` is `""` (in sync), `gone`, `ahead 2`, `behind 1`, `ahead 2, behind 1`.
fn parse_track(name: &str, track: &str) -> UpstreamState {
    if track == "gone" {
        return UpstreamState::Gone {
            name: name.to_owned(),
        };
    }
    let (mut ahead, mut behind) = (0, 0);
    for part in track.split(',').map(str::trim) {
        if let Some(n) = part.strip_prefix("ahead ") {
            ahead = n.parse().unwrap_or(0);
        } else if let Some(n) = part.strip_prefix("behind ") {
            behind = n.parse().unwrap_or(0);
        }
    }
    UpstreamState::Tracking {
        name: name.to_owned(),
        ahead,
        behind,
    }
}

// ----------------------------------------------------------------- log

pub(super) fn parse_log(output: &[u8]) -> GitResult<Vec<CommitSummary>> {
    output
        .split(|&b| b == 0)
        .map(|record| record.strip_prefix(b"\n").unwrap_or(record))
        .filter(|record| !record.is_empty())
        .map(|record| {
            let fields: Vec<&[u8]> = record.splitn(6, |&b| b == UNIT).collect();
            let [id, parent_ids, author, authored, committed, subject] = fields.as_slice() else {
                return Err(GitError::InvalidOutput);
            };
            Ok(CommitSummary {
                id: commit_id(id)?,
                parents: parents(parent_ids)?,
                author_name: text(author),
                authored_at: seconds(authored)?,
                committed_at: seconds(committed)?,
                subject: text(subject),
            })
        })
        .collect()
}

// ------------------------------------------------------------- details

pub(super) struct RawDetails {
    pub id: CommitId,
    pub parents: Vec<CommitId>,
    pub author: Signature,
    pub committer: Signature,
    pub message: String,
}

pub(super) fn parse_details(output: &[u8]) -> GitResult<RawDetails> {
    let record = output.strip_prefix(b"\n").unwrap_or(output);
    let fields: Vec<&[u8]> = record.splitn(9, |&b| b == UNIT).collect();
    let [id, parent_ids, an, ae, at, cn, ce, ct, message] = fields.as_slice() else {
        return Err(GitError::InvalidOutput);
    };
    Ok(RawDetails {
        id: commit_id(id)?,
        parents: parents(parent_ids)?,
        author: Signature {
            name: text(an),
            email: text(ae),
            at: seconds(at)?,
        },
        committer: Signature {
            name: text(cn),
            email: text(ce),
            at: seconds(ct)?,
        },
        // `-z` terminates the record with NUL; messages end with a newline.
        message: text(message)
            .trim_end_matches(|c: char| c == '\0' || c.is_whitespace())
            .to_owned(),
    })
}

// -------------------------------------------------------- file changes

/// One entry of `diff-tree --name-status -z`: status, new path, old path.
pub(super) type NameStatus = (ChangeStatus, PathBuf, Option<PathBuf>);

pub(super) fn parse_name_status(output: &[u8]) -> GitResult<Vec<NameStatus>> {
    let mut tokens = output.split(|&b| b == 0).filter(|t| !t.is_empty());
    let mut changes = Vec::new();
    while let Some(status) = tokens.next() {
        let status_kind = status
            .first()
            .and_then(|&c| ChangeStatus::from_code(c))
            .ok_or(GitError::InvalidOutput)?;
        if matches!(status_kind, ChangeStatus::Renamed | ChangeStatus::Copied) {
            let old = tokens.next().ok_or(GitError::InvalidOutput)?;
            let new = tokens.next().ok_or(GitError::InvalidOutput)?;
            changes.push((status_kind, path(new), Some(path(old))));
        } else {
            let file = tokens.next().ok_or(GitError::InvalidOutput)?;
            changes.push((status_kind, path(file), None));
        }
    }
    Ok(changes)
}

type LineCounts = (Option<u32>, Option<u32>);

/// `diff-tree --numstat -z`. Binary files report `-` and map to `None`.
pub(super) fn parse_numstat(output: &[u8]) -> GitResult<HashMap<PathBuf, LineCounts>> {
    let count = |field: &[u8]| -> Option<u32> { std::str::from_utf8(field).ok()?.parse().ok() };
    let mut tokens = output.split(|&b| b == 0).filter(|t| !t.is_empty());
    let mut counts = HashMap::new();
    while let Some(record) = tokens.next() {
        let fields: Vec<&[u8]> = record.splitn(3, |&b| b == b'\t').collect();
        let [added, removed, name] = fields.as_slice() else {
            return Err(GitError::InvalidOutput);
        };
        let file = if name.is_empty() {
            // Renames: the record is followed by the old and the new path.
            let _old = tokens.next().ok_or(GitError::InvalidOutput)?;
            path(tokens.next().ok_or(GitError::InvalidOutput)?)
        } else {
            path(name)
        };
        counts.insert(file, (count(added), count(removed)));
    }
    Ok(counts)
}

// ---------------------------------------------------------------- diff

/// Parses the unified diff of a single file.
pub(super) fn parse_unified_diff(output: &[u8], truncated: bool) -> FileDiff {
    let source = String::from_utf8_lossy(output);
    let mut lines: Vec<&str> = source.split('\n').collect();
    // A cut-off diff ends mid-line; do not show a half line as if it were whole.
    if truncated || lines.last() == Some(&"") {
        lines.pop();
    }

    let mut diff = FileDiff {
        truncated,
        ..FileDiff::default()
    };
    let mut current: Option<Hunk> = None;
    let (mut old_number, mut new_number) = (0_u32, 0_u32);
    let mut seen_file_header = false;

    for line in lines {
        if let Some(rest) = line.strip_prefix("@@ ") {
            if let Some(done) = current.take() {
                diff.hunks.push(done);
            }
            (old_number, new_number) = hunk_starts(rest);
            current = Some(Hunk {
                header: line.to_owned(),
                lines: Vec::new(),
            });
            continue;
        }

        match current.as_mut() {
            Some(hunk) => {
                // A second file header means the pathspec matched another file;
                // only the first is shown.
                if line.starts_with("diff --git ") {
                    break;
                }
                // Numbers are the line's own position, then the counters advance.
                let (kind, old, new, body) = match line.as_bytes().first() {
                    Some(b'+') => {
                        let own = new_number;
                        new_number += 1;
                        (DiffLineKind::Added, None, Some(own), &line[1..])
                    }
                    Some(b'-') => {
                        let own = old_number;
                        old_number += 1;
                        (DiffLineKind::Removed, Some(own), None, &line[1..])
                    }
                    Some(b'\\') => (DiffLineKind::NoNewline, None, None, line),
                    _ => {
                        let (old_own, new_own) = (old_number, new_number);
                        old_number += 1;
                        new_number += 1;
                        let body = line.strip_prefix(' ').unwrap_or(line);
                        (DiffLineKind::Context, Some(old_own), Some(new_own), body)
                    }
                };
                hunk.lines.push(DiffLine {
                    kind,
                    old_number: old,
                    new_number: new,
                    text: body.to_owned(),
                });
            }
            None => {
                if line.starts_with("diff --git ") {
                    if seen_file_header {
                        break;
                    }
                    seen_file_header = true;
                } else if line.starts_with("Binary files ") || line.starts_with("GIT binary patch")
                {
                    diff.is_binary = true;
                } else if [
                    "new file mode",
                    "deleted file mode",
                    "old mode",
                    "new mode",
                    "rename from",
                    "rename to",
                    "copy from",
                    "copy to",
                    "similarity index",
                ]
                .iter()
                .any(|prefix| line.starts_with(prefix))
                {
                    diff.notes.push(line.to_owned());
                }
            }
        }
    }
    if let Some(done) = current {
        diff.hunks.push(done);
    }
    diff
}

/// `-12,5 +14,7 @@ context` -> (12, 14)
fn hunk_starts(header: &str) -> (u32, u32) {
    let mut numbers = header.split_whitespace().take(2).map(|range| {
        range
            .trim_start_matches(['-', '+'])
            .split(',')
            .next()
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or(0)
    });
    (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0))
}

// --------------------------------------------------------- working tree

pub(super) const MAX_WORKING_TREE_ENTRIES: usize = 5_000;

pub(super) fn parse_working_tree(output: &[u8]) -> GitResult<WorkingTreeChanges> {
    let mut changes = WorkingTreeChanges::default();
    let mut records = output.split(|&b| b == 0).filter(|r| !r.is_empty());
    let push = |changes: &mut WorkingTreeChanges, entry: WorkingTreeEntry| {
        if changes.entries.len() < MAX_WORKING_TREE_ENTRIES {
            changes.entries.push(entry);
        } else {
            changes.truncated = true;
        }
    };

    while let Some(record) = records.next() {
        match record.first() {
            Some(b'1' | b'2') => {
                let is_rename = record[0] == b'2';
                let fields: Vec<&[u8]> = record
                    .splitn(if is_rename { 10 } else { 9 }, |&b| b == b' ')
                    .collect();
                let (xy, name) = match (fields.get(1), fields.last()) {
                    (Some(xy), Some(name)) if xy.len() == 2 && fields.len() >= 9 => (*xy, *name),
                    _ => return Err(GitError::InvalidOutput),
                };
                if is_rename {
                    records.next(); // original path
                }
                if xy[0] != b'.' {
                    push(
                        &mut changes,
                        WorkingTreeEntry {
                            path: path(name),
                            kind: EntryKind::Staged,
                            status: ChangeStatus::from_code(xy[0]),
                        },
                    );
                }
                if xy[1] != b'.' {
                    push(
                        &mut changes,
                        WorkingTreeEntry {
                            path: path(name),
                            kind: EntryKind::Unstaged,
                            status: ChangeStatus::from_code(xy[1]),
                        },
                    );
                }
            }
            Some(b'u') => {
                let name = record
                    .splitn(11, |&b| b == b' ')
                    .nth(10)
                    .ok_or(GitError::InvalidOutput)?;
                push(
                    &mut changes,
                    WorkingTreeEntry {
                        path: path(name),
                        kind: EntryKind::Conflicted,
                        status: Some(ChangeStatus::Unmerged),
                    },
                );
            }
            Some(b'?') => {
                let name = record.strip_prefix(b"? ").ok_or(GitError::InvalidOutput)?;
                push(
                    &mut changes,
                    WorkingTreeEntry {
                        path: path(name),
                        kind: EntryKind::Untracked,
                        status: None,
                    },
                );
            }
            _ => {}
        }
    }

    changes
        .entries
        .sort_by(|a, b| (kind_order(a.kind), &a.path).cmp(&(kind_order(b.kind), &b.path)));
    Ok(changes)
}

fn kind_order(kind: EntryKind) -> u8 {
    match kind {
        EntryKind::Conflicted => 0,
        EntryKind::Staged => 1,
        EntryKind::Unstaged => 2,
        EntryKind::Untracked => 3,
    }
}

// ------------------------------------------------------------- compare

/// `rev-list --left-right --count A...B` prints `left<TAB>right`.
pub(super) fn parse_counts(output: &[u8]) -> GitResult<BranchComparison> {
    let text = String::from_utf8_lossy(output);
    let mut numbers = text.split_whitespace().map(|n| n.parse::<u32>().ok());
    match (
        numbers.next().flatten(),
        numbers.next().flatten(),
        numbers.next(),
    ) {
        (Some(left_only), Some(right_only), None) => Ok(BranchComparison {
            left_only,
            right_only,
        }),
        _ => Err(GitError::InvalidOutput),
    }
}

#[cfg(test)]
mod tests;
