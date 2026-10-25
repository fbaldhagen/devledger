//! Pure parsers for Git's machine-readable output.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;
use std::path::PathBuf;

use devledger_application::ports::{GitError, GitResult};
use devledger_domain::git::{
    CommitId, GitRemote, GitVersion, HeadState, UpstreamState, WorkingTreeStatus,
    redact_url_credentials,
};

/// Result of parsing `git status --porcelain=v2 --branch -z`.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ParsedStatus {
    pub head: HeadState,
    pub upstream: UpstreamState,
    pub working_tree: WorkingTreeStatus,
}

/// Parses porcelain v2 status output (NUL-separated records).
///
/// Reference: <https://git-scm.com/docs/git-status#_porcelain_format_version_2>
pub(super) fn parse_status(output: &[u8]) -> GitResult<ParsedStatus> {
    let mut oid = None;
    let mut head_name = None;
    let mut upstream_name = None;
    let mut ahead_behind = None;
    let mut tree = WorkingTreeStatus::default();

    let mut records = output.split(|&b| b == 0).filter(|r| !r.is_empty());
    while let Some(record) = records.next() {
        let text = String::from_utf8_lossy(record);
        if let Some(header) = text.strip_prefix("# ") {
            match header.split_once(' ') {
                Some(("branch.oid", value)) => oid = Some(value.to_owned()),
                Some(("branch.head", value)) => head_name = Some(value.to_owned()),
                Some(("branch.upstream", value)) => upstream_name = Some(value.to_owned()),
                Some(("branch.ab", value)) => ahead_behind = Some(parse_ahead_behind(value)?),
                _ => {}
            }
            continue;
        }

        match record.first() {
            // Ordinary change, or rename/copy (followed by a separate record
            // holding the original path, which we skip).
            Some(b'1' | b'2') => {
                let (index, worktree) = match record {
                    [_, b' ', x, y, ..] => (*x, *y),
                    _ => return Err(GitError::InvalidOutput),
                };
                tree.staged += u32::from(index != b'.');
                tree.unstaged += u32::from(worktree != b'.');
                if record[0] == b'2' {
                    records.next();
                }
            }
            Some(b'u') => tree.conflicted += 1,
            Some(b'?') => tree.untracked += 1,
            // Ignored files (`!`) are not requested; unknown record types
            // are skipped so newer Git versions keep working.
            _ => {}
        }
    }

    let (oid, head_name) = oid.zip(head_name).ok_or(GitError::InvalidOutput)?;
    let head = if oid == "(initial)" {
        HeadState::Unborn { branch: head_name }
    } else {
        let commit = CommitId::parse(&oid).map_err(|_| GitError::InvalidOutput)?;
        if head_name == "(detached)" {
            HeadState::Detached { commit }
        } else {
            HeadState::Branch {
                name: head_name,
                commit,
            }
        }
    };

    let upstream = match (upstream_name, ahead_behind) {
        (None, _) => UpstreamState::NotConfigured,
        (Some(name), Some((ahead, behind))) => UpstreamState::Tracking {
            name,
            ahead,
            behind,
        },
        // Configured, but Git could not count: the remote branch is gone.
        (Some(name), None) => UpstreamState::Gone { name },
    };

    Ok(ParsedStatus {
        head,
        upstream,
        working_tree: tree,
    })
}

fn parse_ahead_behind(value: &str) -> GitResult<(u32, u32)> {
    let (ahead, behind) = value.split_once(' ').ok_or(GitError::InvalidOutput)?;
    let ahead = ahead.strip_prefix('+').and_then(|n| n.parse().ok());
    let behind = behind.strip_prefix('-').and_then(|n| n.parse().ok());
    ahead.zip(behind).ok_or(GitError::InvalidOutput)
}

/// Parses `git config -z --get-regexp '^remote\..+\.(url|pushurl)$'`.
///
/// Each record is `key\nvalue`. Remote names may contain dots, so the name
/// is whatever lies between `remote.` and the final `.url`/`.pushurl`.
/// Credentials embedded in URLs are removed here, before anything else sees
/// them.
pub(super) fn parse_remotes(output: &[u8]) -> Vec<GitRemote> {
    let mut remotes: Vec<GitRemote> = Vec::new();
    for record in output.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        let text = String::from_utf8_lossy(record);
        let Some((key, value)) = text.split_once('\n') else {
            continue;
        };
        let Some(rest) = key.strip_prefix("remote.") else {
            continue;
        };
        let (name, is_push) = if let Some(name) = rest.strip_suffix(".pushurl") {
            (name, true)
        } else if let Some(name) = rest.strip_suffix(".url") {
            (name, false)
        } else {
            continue;
        };

        let index = if let Some(index) = remotes.iter().position(|r| r.name == name) {
            index
        } else {
            remotes.push(GitRemote {
                name: name.to_owned(),
                fetch_url: None,
                push_url: None,
            });
            remotes.len() - 1
        };
        let url = Some(redact_url_credentials(value));
        if is_push {
            remotes[index].push_url = url;
        } else {
            // With several `url` values Git uses the first for fetching.
            remotes[index].fetch_url = remotes[index].fetch_url.take().or(url);
        }
    }
    remotes.sort_by(|a, b| a.name.cmp(&b.name));
    remotes
}

/// Output of `git rev-parse --show-toplevel --absolute-git-dir --is-shallow-repository`.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ParsedLocation {
    pub root: PathBuf,
    pub git_dir: PathBuf,
    pub is_shallow: bool,
}

/// Exactly three lines: work-tree root, git directory, shallow flag.
///
/// Paths containing a newline would make the lines ambiguous, so such
/// repositories are rejected instead of being mis-parsed. (Locating a work
/// tree on its own, which prints a single path, does not have this limit.)
pub(super) fn parse_location(output: &[u8]) -> GitResult<ParsedLocation> {
    let trimmed = output.strip_suffix(b"\n").ok_or(GitError::InvalidOutput)?;
    let lines: Vec<&[u8]> = trimmed.split(|&b| b == b'\n').collect();
    let [root, git_dir, shallow] = lines.as_slice() else {
        return Err(GitError::InvalidOutput);
    };
    if root.is_empty() || git_dir.is_empty() {
        return Err(GitError::NoWorkTree);
    }
    let is_shallow = match *shallow {
        b"true" => true,
        b"false" => false,
        _ => return Err(GitError::InvalidOutput),
    };
    Ok(ParsedLocation {
        root: PathBuf::from(OsString::from_vec(root.to_vec())),
        git_dir: PathBuf::from(OsString::from_vec(git_dir.to_vec())),
        is_shallow,
    })
}

/// Parses `git --version` output.
pub(super) fn parse_version(output: &[u8]) -> GitResult<GitVersion> {
    GitVersion::parse_output(&String::from_utf8_lossy(output)).ok_or(GitError::InvalidOutput)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OID: &str = "0123456789abcdef0123456789abcdef01234567";

    fn nul(records: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        for record in records {
            out.extend_from_slice(record.as_bytes());
            out.push(0);
        }
        out
    }

    fn status(records: &[&str]) -> ParsedStatus {
        parse_status(&nul(records)).unwrap()
    }

    #[test]
    fn clean_branch_tracking_an_upstream() {
        let parsed = status(&[
            &format!("# branch.oid {OID}"),
            "# branch.head main",
            "# branch.upstream origin/main",
            "# branch.ab +2 -1",
        ]);
        assert_eq!(
            parsed.head,
            HeadState::Branch {
                name: "main".into(),
                commit: CommitId::parse(OID).unwrap()
            }
        );
        assert_eq!(
            parsed.upstream,
            UpstreamState::Tracking {
                name: "origin/main".into(),
                ahead: 2,
                behind: 1
            }
        );
        assert!(parsed.working_tree.is_clean());
    }

    #[test]
    fn unborn_detached_and_missing_upstream() {
        let unborn = status(&["# branch.oid (initial)", "# branch.head main"]);
        assert_eq!(
            unborn.head,
            HeadState::Unborn {
                branch: "main".into()
            }
        );
        assert_eq!(unborn.upstream, UpstreamState::NotConfigured);

        let detached = status(&[&format!("# branch.oid {OID}"), "# branch.head (detached)"]);
        assert_eq!(
            detached.head,
            HeadState::Detached {
                commit: CommitId::parse(OID).unwrap()
            }
        );
    }

    #[test]
    fn upstream_without_counts_means_the_remote_branch_is_gone() {
        let parsed = status(&[
            &format!("# branch.oid {OID}"),
            "# branch.head topic",
            "# branch.upstream origin/topic",
        ]);
        assert_eq!(
            parsed.upstream,
            UpstreamState::Gone {
                name: "origin/topic".into()
            }
        );
    }

    #[test]
    fn counts_staged_unstaged_untracked_and_conflicted_separately() {
        let parsed = status(&[
            "# branch.oid (initial)",
            "# branch.head main",
            "1 A. N... 000000 100644 100644 0000 1111 staged-only.txt",
            "1 .M N... 100644 100644 100644 1111 1111 worktree-only.txt",
            "1 MM N... 100644 100644 100644 1111 2222 both.txt",
            "u UU N... 100644 100644 100644 100644 1 2 3 conflict.txt",
            "? new file with spaces.txt",
            "? dir/",
            "! ignored.log",
        ]);
        assert_eq!(
            parsed.working_tree,
            WorkingTreeStatus {
                staged: 2,
                unstaged: 2,
                untracked: 2,
                conflicted: 1
            }
        );
    }

    #[test]
    fn renames_consume_their_extra_path_record() {
        let parsed = status(&[
            "# branch.oid (initial)",
            "# branch.head main",
            "2 R. N... 100644 100644 100644 1111 1111 R100 new name.txt",
            "old name.txt",
            "? after.txt",
        ]);
        assert_eq!(
            parsed.working_tree,
            WorkingTreeStatus {
                staged: 1,
                unstaged: 0,
                untracked: 1,
                conflicted: 0
            }
        );
    }

    #[test]
    fn rejects_output_without_branch_headers_or_with_bad_numbers() {
        assert_eq!(parse_status(&nul(&["? x"])), Err(GitError::InvalidOutput));
        assert_eq!(
            parse_status(&nul(&[
                &format!("# branch.oid {OID}"),
                "# branch.head main",
                "# branch.ab +x -y"
            ])),
            Err(GitError::InvalidOutput)
        );
        assert_eq!(
            parse_status(&nul(&["# branch.oid nothex", "# branch.head main"])),
            Err(GitError::InvalidOutput)
        );
    }

    #[test]
    fn skips_unknown_record_types() {
        let parsed = status(&[
            "# branch.oid (initial)",
            "# branch.head main",
            "Z future thing",
        ]);
        assert!(parsed.working_tree.is_clean());
    }

    #[test]
    fn remotes_are_grouped_sorted_and_stripped_of_credentials() {
        let output = nul(&[
            "remote.origin.url\nhttps://user:secret@github.com/o/r.git",
            "remote.origin.pushurl\ngit@github.com:o/r.git",
            "remote.my.fork.url\nhttps://example.com/fork.git",
            "remote.origin.url\nhttps://ignored.example/second",
            "remote.broken",
        ]);
        let remotes = parse_remotes(&output);
        assert_eq!(remotes.len(), 2);
        assert_eq!(remotes[0].name, "my.fork");
        assert_eq!(remotes[1].name, "origin");
        assert_eq!(
            remotes[1].fetch_url.as_deref(),
            Some("https://github.com/o/r.git")
        );
        assert_eq!(
            remotes[1].push_url.as_deref(),
            Some("git@github.com:o/r.git")
        );
    }

    #[test]
    fn no_remote_configuration_gives_an_empty_list() {
        assert!(parse_remotes(b"").is_empty());
    }

    #[test]
    fn location_parses_paths_with_spaces_and_unicode() {
        let parsed =
            parse_location("/tmp/my repo é\n/tmp/my repo é/.git\ntrue\n".as_bytes()).unwrap();
        assert_eq!(parsed.root, PathBuf::from("/tmp/my repo é"));
        assert_eq!(parsed.git_dir, PathBuf::from("/tmp/my repo é/.git"));
        assert!(parsed.is_shallow);
    }

    #[test]
    fn location_refuses_ambiguous_paths_containing_newlines() {
        let output = b"/tmp/odd\nname\n/tmp/odd\nname/.git\nfalse\n";
        assert_eq!(parse_location(output), Err(GitError::InvalidOutput));
    }

    #[test]
    fn location_rejects_malformed_output() {
        assert_eq!(
            parse_location(b"/r\n/r/.git\nmaybe\n"),
            Err(GitError::InvalidOutput)
        );
        assert_eq!(
            parse_location(b"/r/.git\nfalse\n"),
            Err(GitError::InvalidOutput)
        );
        assert_eq!(parse_location(b""), Err(GitError::InvalidOutput));
    }

    #[test]
    fn version_output_is_parsed() {
        assert_eq!(
            parse_version(b"git version 2.43.0\n"),
            Ok(GitVersion::new(2, 43, 0))
        );
        assert_eq!(parse_version(b"nonsense"), Err(GitError::InvalidOutput));
    }
}
