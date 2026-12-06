//! Wording and formatting for the Git Explorer (pure; no widgets).

use devledger_domain::git::{
    ChangeStatus, DiffLineKind, Divergence, EntryKind, FileChange, FileDiff, GitRef, RefKind,
    UpstreamState, WorkingTreeChanges, WorkingTreeEntry,
};

use crate::text::count;

// ----------------------------------------------------------- sidebar

/// One row of the left-hand list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarItem {
    AllBranches,
    LocalChanges { summary: String },
    Ref(GitRef),
}

/// Compact upstream description for a branch row.
#[must_use]
pub fn upstream_phrase(state: &UpstreamState) -> Option<String> {
    match (state, state.divergence()) {
        (UpstreamState::NotConfigured, _) | (UpstreamState::Tracking { .. }, None) => None,
        (UpstreamState::Gone { .. }, _) => Some("upstream gone".to_owned()),
        (UpstreamState::Tracking { name, .. }, Some(Divergence::InSync)) => {
            Some(format!("in sync with {name}"))
        }
        (UpstreamState::Tracking { name, .. }, Some(Divergence::Ahead(n))) => {
            Some(format!("{} ahead of {name}", count(n, "commit")))
        }
        (UpstreamState::Tracking { name, .. }, Some(Divergence::Behind(n))) => {
            Some(format!("{} behind {name}", count(n, "commit")))
        }
        (UpstreamState::Tracking { name, .. }, Some(Divergence::Diverged { ahead, behind })) => {
            Some(format!("{ahead} ahead, {behind} behind {name}"))
        }
    }
}

/// Subtitle under a branch or tag name.
#[must_use]
pub fn ref_subtitle(reference: &GitRef) -> String {
    match reference.kind {
        RefKind::LocalBranch => {
            let base = if reference.is_head {
                "Current branch"
            } else {
                "Branch"
            };
            match upstream_phrase(&reference.upstream) {
                Some(upstream) => format!("{base} · {upstream}"),
                None => base.to_owned(),
            }
        }
        RefKind::RemoteBranch => "Remote branch".to_owned(),
        RefKind::Tag if reference.annotated => "Annotated tag".to_owned(),
        RefKind::Tag => "Tag".to_owned(),
    }
}

/// "2 staged · 1 unstaged" or "No local changes".
#[must_use]
pub fn working_tree_summary(changes: &WorkingTreeChanges) -> String {
    let tally = |kind: EntryKind| {
        u32::try_from(changes.entries.iter().filter(|e| e.kind == kind).count()).unwrap_or(u32::MAX)
    };
    let parts: Vec<String> = [
        (tally(EntryKind::Conflicted), "conflicted"),
        (tally(EntryKind::Staged), "staged"),
        (tally(EntryKind::Unstaged), "unstaged"),
        (tally(EntryKind::Untracked), "untracked"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, label)| format!("{n} {label}"))
    .collect();
    if parts.is_empty() {
        "No local changes".to_owned()
    } else if changes.truncated {
        format!("{} (list cut short)", parts.join(" · "))
    } else {
        parts.join(" · ")
    }
}

// ------------------------------------------------------- file lists

/// Title and subtitle for a changed file.
#[must_use]
pub fn file_row(change: &FileChange) -> (String, String) {
    let path = change.path.to_string_lossy();
    let title = match &change.old_path {
        Some(old) => format!("{} → {path}", old.to_string_lossy()),
        None => path.into_owned(),
    };
    let counts = match (change.additions, change.deletions) {
        (Some(added), Some(removed)) => format!(" · +{added} -{removed}"),
        _ if matches!(change.status, ChangeStatus::Unmerged) => String::new(),
        _ => " · binary".to_owned(),
    };
    (title, format!("{}{counts}", change.status.label()))
}

/// A working-tree entry as a file change (no line counts are known).
#[must_use]
pub fn entry_change(entry: &WorkingTreeEntry) -> FileChange {
    FileChange {
        path: entry.path.clone(),
        old_path: None,
        status: entry.status.unwrap_or(ChangeStatus::Added),
        additions: None,
        deletions: None,
    }
}

/// Title and subtitle for a working-tree entry.
#[must_use]
pub fn entry_row(entry: &WorkingTreeEntry) -> (String, String) {
    let group = match entry.kind {
        EntryKind::Conflicted => "Conflicted",
        EntryKind::Staged => "Staged",
        EntryKind::Unstaged => "Unstaged",
        EntryKind::Untracked => "Untracked",
    };
    let detail = entry
        .status
        .map_or(String::new(), |s| format!(" · {}", s.label()));
    (
        entry.path.to_string_lossy().into_owned(),
        format!("{group}{detail}"),
    )
}

// ------------------------------------------------------------- diffs

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineStyle {
    Context,
    Added,
    Removed,
    Hunk,
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledLine {
    pub text: String,
    pub style: LineStyle,
}

/// Lays a parsed diff out as lines of text with line-number gutters.
#[must_use]
pub fn format_diff(diff: &FileDiff) -> Vec<StyledLine> {
    let note = |text: &str| StyledLine {
        text: text.to_owned(),
        style: LineStyle::Note,
    };
    let mut out: Vec<StyledLine> = diff.notes.iter().map(|n| note(n)).collect();

    if diff.is_binary {
        out.push(note("Binary file: contents are not shown."));
    }

    let widest = diff
        .hunks
        .iter()
        .flat_map(|h| &h.lines)
        .flat_map(|l| [l.old_number, l.new_number])
        .flatten()
        .max()
        .unwrap_or(0);
    let width = widest.to_string().len().max(3);

    for hunk in &diff.hunks {
        out.push(StyledLine {
            text: hunk.header.clone(),
            style: LineStyle::Hunk,
        });
        for line in &hunk.lines {
            let number =
                |n: Option<u32>| n.map_or_else(|| " ".repeat(width), |n| format!("{n:>width$}"));
            let (marker, style) = match line.kind {
                DiffLineKind::Context => (' ', LineStyle::Context),
                DiffLineKind::Added => ('+', LineStyle::Added),
                DiffLineKind::Removed => ('-', LineStyle::Removed),
                DiffLineKind::NoNewline => (' ', LineStyle::Note),
            };
            out.push(StyledLine {
                text: format!(
                    "{} {}  {marker}{}",
                    number(line.old_number),
                    number(line.new_number),
                    line.text
                ),
                style,
            });
        }
    }

    if diff.hunks.is_empty() && !diff.is_binary {
        out.push(note(if diff.notes.is_empty() {
            "No changes to show."
        } else {
            "No content changes."
        }));
    }
    if diff.truncated {
        out.push(note("Diff truncated: it is too large to show in full."));
    }
    out
}

// ----------------------------------------------------------- hover text

/// Longest subject shown in a hover tip; the row itself may cut it much sooner.
const TIP_SUBJECT_CHARS: usize = 300;
/// Most references named in a hover tip before "and N more".
const TIP_REFS: usize = 12;

/// What the hover tip of a commit row says: the whole subject, who and when,
/// every reference that points here (the row may show only a few) and how
/// many branch lines the graph had to fold in this row.
///
/// Plain text (never markup), because subjects and branch names come from the
/// repository and are untrusted.
#[must_use]
pub fn commit_tooltip(
    subject: &str,
    short_hash: &str,
    author: &str,
    when: &str,
    references: &[String],
    folded_lanes: u16,
) -> String {
    let subject = subject.trim();
    let subject = if subject.chars().count() > TIP_SUBJECT_CHARS {
        let cut: String = subject.chars().take(TIP_SUBJECT_CHARS).collect();
        format!("{}…", cut.trim_end())
    } else if subject.is_empty() {
        "(no subject)".to_owned()
    } else {
        subject.to_owned()
    };
    let mut lines = vec![subject, format!("{short_hash} · {author} · {when}")];
    if !references.is_empty() {
        let shown: Vec<&str> = references
            .iter()
            .take(TIP_REFS)
            .map(String::as_str)
            .collect();
        let more = if references.len() > TIP_REFS {
            format!(" and {} more", references.len() - TIP_REFS)
        } else {
            String::new()
        };
        lines.push(format!("{}{more}", shown.join(", ")));
    }
    if folded_lanes > 0 {
        // The "+N" in the row is terse; say what it means.
        lines.push(format!(
            "Not drawn separately here: {} (folded into the last lane).",
            count(u32::from(folded_lanes), "branch line")
        ));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use devledger_domain::common::Timestamp;
    use devledger_domain::git::{CommitId, DiffLine, Hunk};

    use super::*;

    fn reference(kind: RefKind, is_head: bool, upstream: UpstreamState, annotated: bool) -> GitRef {
        GitRef {
            full_name: "refs/heads/x".into(),
            kind,
            target: CommitId::parse(&"a".repeat(40)).unwrap(),
            is_head,
            upstream,
            annotated,
            tip_time: Some(Timestamp::from_unix_millis(0)),
            tip_subject: None,
        }
    }

    fn tracking(ahead: u32, behind: u32) -> UpstreamState {
        UpstreamState::Tracking {
            name: "origin/x".into(),
            ahead,
            behind,
        }
    }

    #[test]
    fn branch_subtitles_mention_head_and_upstream() {
        let head = reference(RefKind::LocalBranch, true, tracking(2, 0), false);
        assert_eq!(
            ref_subtitle(&head),
            "Current branch · 2 commits ahead of origin/x"
        );
        let plain = reference(
            RefKind::LocalBranch,
            false,
            UpstreamState::NotConfigured,
            false,
        );
        assert_eq!(ref_subtitle(&plain), "Branch");
        let diverged = reference(RefKind::LocalBranch, false, tracking(1, 3), false);
        assert_eq!(
            ref_subtitle(&diverged),
            "Branch · 1 ahead, 3 behind origin/x"
        );
        let gone = reference(
            RefKind::LocalBranch,
            false,
            UpstreamState::Gone { name: "o/x".into() },
            false,
        );
        assert_eq!(ref_subtitle(&gone), "Branch · upstream gone");
    }

    #[test]
    fn remote_branches_and_tags_have_plain_subtitles() {
        assert_eq!(
            ref_subtitle(&reference(
                RefKind::RemoteBranch,
                false,
                UpstreamState::NotConfigured,
                false
            )),
            "Remote branch"
        );
        assert_eq!(
            ref_subtitle(&reference(
                RefKind::Tag,
                false,
                UpstreamState::NotConfigured,
                true
            )),
            "Annotated tag"
        );
        assert_eq!(
            ref_subtitle(&reference(
                RefKind::Tag,
                false,
                UpstreamState::NotConfigured,
                false
            )),
            "Tag"
        );
    }

    fn entry(kind: EntryKind, path: &str, status: Option<ChangeStatus>) -> WorkingTreeEntry {
        WorkingTreeEntry {
            path: PathBuf::from(path),
            kind,
            status,
        }
    }

    #[test]
    fn working_tree_summary_counts_each_kind() {
        let changes = WorkingTreeChanges {
            entries: vec![
                entry(EntryKind::Staged, "a", Some(ChangeStatus::Added)),
                entry(EntryKind::Staged, "b", Some(ChangeStatus::Modified)),
                entry(EntryKind::Untracked, "c", None),
            ],
            truncated: false,
        };
        assert_eq!(working_tree_summary(&changes), "2 staged · 1 untracked");
        assert_eq!(
            working_tree_summary(&WorkingTreeChanges::default()),
            "No local changes"
        );
        let cut = WorkingTreeChanges {
            truncated: true,
            ..changes
        };
        assert!(working_tree_summary(&cut).ends_with("(list cut short)"));
    }

    #[test]
    fn file_rows_show_counts_renames_and_binary() {
        let modified = FileChange {
            path: "src/a.rs".into(),
            old_path: None,
            status: ChangeStatus::Modified,
            additions: Some(3),
            deletions: Some(1),
        };
        assert_eq!(
            file_row(&modified),
            ("src/a.rs".to_owned(), "Modified · +3 -1".to_owned())
        );

        let renamed = FileChange {
            old_path: Some("old.rs".into()),
            status: ChangeStatus::Renamed,
            ..modified.clone()
        };
        assert_eq!(file_row(&renamed).0, "old.rs → src/a.rs");

        let binary = FileChange {
            additions: None,
            deletions: None,
            ..modified
        };
        assert_eq!(file_row(&binary).1, "Modified · binary");
    }

    #[test]
    fn entries_map_to_changes_and_rows() {
        let e = entry(
            EntryKind::Unstaged,
            "dir/f.txt",
            Some(ChangeStatus::Modified),
        );
        assert_eq!(
            entry_row(&e),
            ("dir/f.txt".to_owned(), "Unstaged · Modified".to_owned())
        );
        assert_eq!(entry_change(&e).path, PathBuf::from("dir/f.txt"));
        assert_eq!(
            entry_row(&entry(EntryKind::Untracked, "n", None)).1,
            "Untracked"
        );
    }

    fn line(kind: DiffLineKind, old: Option<u32>, new: Option<u32>, text: &str) -> DiffLine {
        DiffLine {
            kind,
            old_number: old,
            new_number: new,
            text: text.to_owned(),
        }
    }

    #[test]
    fn diffs_get_gutters_markers_and_styles() {
        let diff = FileDiff {
            notes: vec!["rename from a".into()],
            hunks: vec![Hunk {
                header: "@@ -1,2 +1,2 @@".into(),
                lines: vec![
                    line(DiffLineKind::Context, Some(1), Some(1), "keep"),
                    line(DiffLineKind::Removed, Some(2), None, "old"),
                    line(DiffLineKind::Added, None, Some(2), "new"),
                    line(
                        DiffLineKind::NoNewline,
                        None,
                        None,
                        "\\ No newline at end of file",
                    ),
                ],
            }],
            is_binary: false,
            truncated: false,
        };

        let out = format_diff(&diff);

        assert_eq!(
            out[0],
            StyledLine {
                text: "rename from a".into(),
                style: LineStyle::Note
            }
        );
        assert_eq!(out[1].style, LineStyle::Hunk);
        assert_eq!(out[2].text, "  1   1   keep");
        assert_eq!(out[3].text, "  2      -old");
        assert_eq!(out[3].style, LineStyle::Removed);
        assert_eq!(out[4].text, "      2  +new");
        assert_eq!(out[4].style, LineStyle::Added);
        assert_eq!(out[5].style, LineStyle::Note);
    }

    #[test]
    fn gutters_widen_for_large_line_numbers() {
        let diff = FileDiff {
            hunks: vec![Hunk {
                header: "@@".into(),
                lines: vec![line(DiffLineKind::Added, None, Some(123_456), "x")],
            }],
            ..FileDiff::default()
        };
        assert_eq!(format_diff(&diff)[1].text, "       123456  +x");
    }

    #[test]
    fn binary_empty_and_truncated_diffs_explain_themselves() {
        let binary = FileDiff {
            is_binary: true,
            ..FileDiff::default()
        };
        assert!(
            format_diff(&binary)
                .iter()
                .any(|l| l.text.starts_with("Binary file"))
        );

        let empty = FileDiff::default();
        assert_eq!(format_diff(&empty)[0].text, "No changes to show.");

        let rename_only = FileDiff {
            notes: vec!["rename from a".into()],
            ..FileDiff::default()
        };
        assert_eq!(
            format_diff(&rename_only).last().unwrap().text,
            "No content changes."
        );

        let cut = FileDiff {
            truncated: true,
            ..FileDiff::default()
        };
        assert!(
            format_diff(&cut)
                .last()
                .unwrap()
                .text
                .starts_with("Diff truncated")
        );
    }

    #[test]
    fn the_hover_text_has_subject_then_who_and_when_then_references() {
        let tip = commit_tooltip(
            "Fix the thing",
            "abc1234",
            "Ada",
            "09/30/25 11:08",
            &["main".into(), "origin/main".into(), "v1".into()],
            0,
        );
        assert_eq!(
            tip,
            "Fix the thing\nabc1234 · Ada · 09/30/25 11:08\nmain, origin/main, v1"
        );
    }

    #[test]
    fn the_hover_text_omits_the_reference_line_when_there_are_none() {
        let tip = commit_tooltip("Subject", "abc1234", "Ada", "today", &[], 0);
        assert_eq!(tip.lines().count(), 2);
    }

    #[test]
    fn folded_lanes_are_explained_with_the_right_plural() {
        let one = commit_tooltip("S", "abc1234", "Ada", "today", &[], 1);
        assert!(
            one.ends_with("Not drawn separately here: 1 branch line (folded into the last lane)."),
            "{one}"
        );
        let many = commit_tooltip("S", "abc1234", "Ada", "today", &["main".into()], 5);
        let last = many.lines().last().unwrap();
        assert!(last.contains("5 branch lines"), "{last}");
        assert_eq!(many.lines().count(), 4, "references stay on their own line");
        let none = commit_tooltip("S", "abc1234", "Ada", "today", &[], 0);
        assert!(!none.contains("folded"));
    }

    #[test]
    fn exactly_the_most_references_are_all_listed_without_a_count() {
        let refs: Vec<String> = (0..TIP_REFS).map(|n| format!("b{n}")).collect();
        let tip = commit_tooltip("S", "abc1234", "Ada", "today", &refs, 0);
        let last = tip.lines().last().unwrap();
        assert!(last.ends_with("b11"), "{last}");
        assert!(!last.contains("more"));
    }

    #[test]
    fn a_missing_subject_is_named_rather_than_left_blank() {
        let tip = commit_tooltip("   ", "abc1234", "Ada", "today", &[], 0);
        assert!(tip.starts_with("(no subject)\n"));
    }

    #[test]
    fn a_huge_subject_is_cut_on_a_character_boundary() {
        let subject = "é".repeat(1000);
        let tip = commit_tooltip(&subject, "abc1234", "Ada", "today", &[], 0);
        let first = tip.lines().next().unwrap();
        assert_eq!(first.chars().count(), TIP_SUBJECT_CHARS + 1);
        assert!(first.ends_with('…'));
    }

    #[test]
    fn a_subject_at_exactly_the_limit_is_kept_whole() {
        let subject = "x".repeat(TIP_SUBJECT_CHARS);
        let tip = commit_tooltip(&subject, "abc1234", "Ada", "today", &[], 0);
        assert_eq!(tip.lines().next().unwrap(), subject);
    }

    #[test]
    fn many_references_are_counted_not_listed_without_end() {
        let refs: Vec<String> = (0..15).map(|n| format!("b{n}")).collect();
        let tip = commit_tooltip("S", "abc1234", "Ada", "today", &refs, 0);
        let last = tip.lines().last().unwrap();
        assert!(last.ends_with("b11 and 3 more"), "{last}");
        assert!(!last.contains("b12"));
    }

    #[test]
    fn markup_in_a_subject_stays_literal_text() {
        let tip = commit_tooltip("<b>x</b> & <a href='y'>", "abc1234", "Ada", "t", &[], 0);
        assert!(tip.starts_with("<b>x</b> & <a href='y'>"));
    }
}
