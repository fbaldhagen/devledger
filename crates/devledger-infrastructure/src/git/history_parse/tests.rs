use std::fmt::Write as _;

use super::*;

const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const C: &str = "cccccccccccccccccccccccccccccccccccccccc";

fn join(parts: &[&str], sep: u8) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            out.push(sep);
        }
        out.extend_from_slice(part.as_bytes());
    }
    out
}

fn ref_line(fields: [&str; 10]) -> String {
    String::from_utf8(join(&fields, 0)).unwrap()
}

#[test]
#[allow(clippy::too_many_lines)] // one long table of sample ref records
fn refs_cover_branches_remotes_and_tags() {
    let output = [
        // current branch, ahead 2 / behind 1 of its upstream
        ref_line([
            "refs/heads/main",
            A,
            "commit",
            "",
            "",
            "*",
            "origin/main",
            "ahead 2, behind 1",
            "1700000000",
            "Fix it",
        ]),
        // branch whose upstream disappeared
        ref_line([
            "refs/heads/old",
            B,
            "commit",
            "",
            "",
            " ",
            "origin/old",
            "gone",
            "1600000000",
            "Old",
        ]),
        // no upstream
        ref_line([
            "refs/heads/local",
            B,
            "commit",
            "",
            "",
            " ",
            "",
            "",
            "1600000001",
            "Local",
        ]),
        ref_line([
            "refs/remotes/origin/main",
            A,
            "commit",
            "",
            "",
            " ",
            "",
            "",
            "1700000000",
            "Fix it",
        ]),
        ref_line([
            "refs/remotes/origin/HEAD",
            A,
            "commit",
            "",
            "",
            " ",
            "",
            "",
            "1700000000",
            "Fix it",
        ]),
        ref_line([
            "refs/tags/light",
            C,
            "commit",
            "",
            "",
            " ",
            "",
            "",
            "1500000000",
            "Tagged",
        ]),
        ref_line([
            "refs/tags/annotated",
            B,
            "tag",
            A,
            "commit",
            " ",
            "",
            "",
            "1500000001",
            "Release 1",
        ]),
        // a tag pointing at a tree is not part of the commit graph
        ref_line([
            "refs/tags/tree-tag",
            B,
            "tag",
            C,
            "tree",
            " ",
            "",
            "",
            "1",
            "x",
        ]),
    ]
    .join("\n");

    let refs = parse_refs(output.as_bytes()).unwrap();
    let names: Vec<_> = refs.iter().map(|r| r.full_name.as_str()).collect();
    assert_eq!(
        names,
        [
            "refs/heads/local",
            "refs/heads/main",
            "refs/heads/old",
            "refs/remotes/origin/main",
            "refs/tags/annotated",
            "refs/tags/light"
        ]
    );

    let main = refs.iter().find(|r| r.short_name() == "main").unwrap();
    assert!(main.is_head);
    assert_eq!(
        main.upstream,
        UpstreamState::Tracking {
            name: "origin/main".into(),
            ahead: 2,
            behind: 1
        }
    );
    assert_eq!(main.tip_subject.as_deref(), Some("Fix it"));
    assert_eq!(
        main.tip_time,
        Some(Timestamp::from_unix_millis(1_700_000_000_000))
    );

    let old = refs.iter().find(|r| r.short_name() == "old").unwrap();
    assert_eq!(
        old.upstream,
        UpstreamState::Gone {
            name: "origin/old".into()
        }
    );
    let local = refs.iter().find(|r| r.short_name() == "local").unwrap();
    assert_eq!(local.upstream, UpstreamState::NotConfigured);

    let annotated = refs.iter().find(|r| r.short_name() == "annotated").unwrap();
    assert!(annotated.annotated);
    assert_eq!(
        annotated.target.as_str(),
        A,
        "annotated tags are peeled to their commit"
    );
}

#[test]
fn an_in_sync_upstream_has_zero_counts() {
    let line = ref_line([
        "refs/heads/m",
        A,
        "commit",
        "",
        "",
        "*",
        "origin/m",
        "",
        "1",
        "s",
    ]);
    let refs = parse_refs(line.as_bytes()).unwrap();
    assert_eq!(
        refs[0].upstream,
        UpstreamState::Tracking {
            name: "origin/m".into(),
            ahead: 0,
            behind: 0
        }
    );
}

#[test]
fn malformed_ref_records_are_rejected() {
    assert_eq!(
        parse_refs(b"refs/heads/x\0abc").unwrap_err(),
        GitError::InvalidOutput
    );
}

fn log_record(id: &str, parents: &str, subject: &str) -> Vec<u8> {
    let mut out = join(
        &[
            id,
            parents,
            "Ada Lovelace",
            "1700000000",
            "1700000100",
            subject,
        ],
        UNIT,
    );
    out.push(0);
    out
}

#[test]
fn log_records_become_commit_summaries() {
    let mut output = log_record(A, &format!("{B} {C}"), "Merge it");
    output.extend(log_record(B, "", "Root | with — odd ✓ chars"));

    let commits = parse_log(&output).unwrap();

    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].parents.len(), 2);
    assert!(commits[0].is_merge());
    assert_eq!(commits[0].author_name, "Ada Lovelace");
    assert_eq!(
        commits[0].authored_at,
        Timestamp::from_unix_millis(1_700_000_000_000)
    );
    assert_eq!(
        commits[0].committed_at,
        Timestamp::from_unix_millis(1_700_000_100_000)
    );
    assert!(commits[1].parents.is_empty());
    assert_eq!(commits[1].subject, "Root | with — odd ✓ chars");
}

#[test]
fn log_tolerates_newline_separators_and_empty_output() {
    assert!(parse_log(b"").unwrap().is_empty());
    let mut output = log_record(A, "", "one");
    output.push(b'\n'); // `tformat` may add a newline after each NUL record
    output.extend(log_record(B, "", "two"));
    assert_eq!(parse_log(&output).unwrap().len(), 2);
}

#[test]
fn log_rejects_garbage() {
    assert_eq!(
        parse_log(b"not a record").unwrap_err(),
        GitError::InvalidOutput
    );
    let bad_id = join(&["xyz", "", "n", "1", "1", "s"], UNIT);
    assert_eq!(parse_log(&bad_id).unwrap_err(), GitError::InvalidOutput);
}

#[test]
fn details_keep_the_whole_multi_line_message() {
    let message = "Subject line\n\nBody with\nseveral lines.\n\0";
    let record = join(
        &[
            A,
            B,
            "Ada",
            "ada@example.invalid",
            "1700000000",
            "Grace",
            "grace@example.invalid",
            "1700000500",
            message,
        ],
        UNIT,
    );

    let details = parse_details(&record).unwrap();

    assert_eq!(details.id.as_str(), A);
    assert_eq!(details.parents.len(), 1);
    assert_eq!(details.author.email, "ada@example.invalid");
    assert_eq!(details.committer.name, "Grace");
    assert_eq!(
        details.committer.at,
        Timestamp::from_unix_millis(1_700_000_500_000)
    );
    assert_eq!(details.message, "Subject line\n\nBody with\nseveral lines.");
}

#[test]
fn name_status_handles_renames_and_odd_paths() {
    let output =
        b"M\0src/a.rs\0A\0with space/\xc3\xa9.txt\0D\0gone.txt\0R100\0old name.txt\0new name.txt\0";
    let changes = parse_name_status(output).unwrap();

    assert_eq!(changes.len(), 4);
    assert_eq!(
        changes[0],
        (ChangeStatus::Modified, PathBuf::from("src/a.rs"), None)
    );
    assert_eq!(changes[1].1, PathBuf::from("with space/é.txt"));
    assert_eq!(changes[2].0, ChangeStatus::Deleted);
    assert_eq!(
        changes[3],
        (
            ChangeStatus::Renamed,
            PathBuf::from("new name.txt"),
            Some(PathBuf::from("old name.txt"))
        )
    );
}

#[test]
fn name_status_rejects_unknown_codes_and_truncation() {
    assert_eq!(
        parse_name_status(b"Z\0x\0").unwrap_err(),
        GitError::InvalidOutput
    );
    assert_eq!(
        parse_name_status(b"R90\0only-old\0").unwrap_err(),
        GitError::InvalidOutput
    );
    assert!(parse_name_status(b"").unwrap().is_empty());
}

#[test]
fn numstat_reports_counts_binary_files_and_renames() {
    let output = b"3\t1\tsrc/a.rs\0-\t-\timage.png\x005\t0\t\0old.txt\0new.txt\0";
    let counts = parse_numstat(output).unwrap();

    assert_eq!(counts[&PathBuf::from("src/a.rs")], (Some(3), Some(1)));
    assert_eq!(
        counts[&PathBuf::from("image.png")],
        (None, None),
        "binary: no counts"
    );
    assert_eq!(
        counts[&PathBuf::from("new.txt")],
        (Some(5), Some(0)),
        "renames are keyed by the new path"
    );
}

const DIFF: &str = "diff --git a/f.txt b/f.txt\n\
index 111..222 100644\n\
--- a/f.txt\n\
+++ b/f.txt\n\
@@ -1,4 +1,5 @@ fn main() {\n\
 keep\n\
-old\n\
+new\n\
+extra\n\
 tail\n\
\\ No newline at end of file\n\
@@ -20 +21 @@\n\
-x\n\
+y\n";

#[test]
fn unified_diffs_get_line_numbers_and_kinds() {
    let diff = parse_unified_diff(DIFF.as_bytes(), false);

    assert_eq!(diff.hunks.len(), 2);
    assert_eq!(diff.hunks[0].header, "@@ -1,4 +1,5 @@ fn main() {");
    let lines = &diff.hunks[0].lines;
    assert_eq!(
        (lines[0].kind, lines[0].old_number, lines[0].new_number),
        (DiffLineKind::Context, Some(1), Some(1))
    );
    assert_eq!(
        (lines[1].kind, lines[1].old_number, lines[1].new_number),
        (DiffLineKind::Removed, Some(2), None)
    );
    assert_eq!(
        (lines[2].kind, lines[2].old_number, lines[2].new_number),
        (DiffLineKind::Added, None, Some(2))
    );
    assert_eq!(lines[3].new_number, Some(3));
    assert_eq!(lines[3].text, "extra");
    assert_eq!(lines[5].kind, DiffLineKind::NoNewline);

    // The second hunk restarts from its own header.
    assert_eq!(diff.hunks[1].lines[0].old_number, Some(20));
    assert_eq!(diff.hunks[1].lines[1].new_number, Some(21));
    assert!(!diff.truncated && !diff.is_binary);
}

#[test]
fn diff_headers_become_notes_and_binary_is_detected() {
    let rename = "diff --git a/o b/n\nsimilarity index 90%\nrename from o\nrename to n\nindex 1..2 100644\n--- a/o\n+++ b/n\n@@ -1 +1 @@\n-a\n+b\n";
    let diff = parse_unified_diff(rename.as_bytes(), false);
    assert_eq!(
        diff.notes,
        ["similarity index 90%", "rename from o", "rename to n"]
    );
    assert_eq!(diff.hunks.len(), 1);

    let binary =
        "diff --git a/i.png b/i.png\nindex 1..2 100644\nBinary files a/i.png and b/i.png differ\n";
    let diff = parse_unified_diff(binary.as_bytes(), false);
    assert!(diff.is_binary);
    assert!(diff.hunks.is_empty());
}

#[test]
fn a_truncated_diff_drops_the_partial_last_line_and_says_so() {
    let cut = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n a\n-b\n+half a li";
    let diff = parse_unified_diff(cut.as_bytes(), true);
    assert!(diff.truncated);
    let texts: Vec<_> = diff.hunks[0]
        .lines
        .iter()
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(texts, ["a", "b"], "the incomplete line is not shown");
}

#[test]
fn a_second_file_in_the_output_is_ignored() {
    let two = "diff --git a/a b/a\n@@ -1 +1 @@\n-1\n+2\ndiff --git a/b b/b\n@@ -1 +1 @@\n-x\n+y\n";
    let diff = parse_unified_diff(two.as_bytes(), false);
    assert_eq!(diff.hunks.len(), 1);
}

#[test]
fn hunk_headers_without_counts_parse() {
    assert_eq!(hunk_starts("-20 +21 @@"), (20, 21));
    assert_eq!(hunk_starts("-0,0 +1,3 @@ ctx"), (0, 1));
}

#[test]
fn working_tree_entries_are_split_by_kind() {
    let output = "# not used\0\
1 M. N... 100644 100644 100644 aaa bbb staged only.txt\0\
1 .M N... 100644 100644 100644 aaa bbb unstaged.txt\0\
1 MM N... 100644 100644 100644 aaa bbb both.txt\0\
1 A. N... 000000 100644 100644 000 bbb added.txt\0\
u UU N... 100644 100644 100644 100644 a b c conflict.txt\0\
? untracked file.txt\0\
? dir/\0";

    let changes = parse_working_tree(output.as_bytes()).unwrap();

    let summary: Vec<_> = changes
        .entries
        .iter()
        .map(|e| (e.kind, e.path.to_str().unwrap().to_owned(), e.status))
        .collect();
    assert_eq!(
        summary,
        vec![
            (
                EntryKind::Conflicted,
                "conflict.txt".into(),
                Some(ChangeStatus::Unmerged)
            ),
            (
                EntryKind::Staged,
                "added.txt".into(),
                Some(ChangeStatus::Added)
            ),
            (
                EntryKind::Staged,
                "both.txt".into(),
                Some(ChangeStatus::Modified)
            ),
            (
                EntryKind::Staged,
                "staged only.txt".into(),
                Some(ChangeStatus::Modified)
            ),
            (
                EntryKind::Unstaged,
                "both.txt".into(),
                Some(ChangeStatus::Modified)
            ),
            (
                EntryKind::Unstaged,
                "unstaged.txt".into(),
                Some(ChangeStatus::Modified)
            ),
            (EntryKind::Untracked, "dir/".into(), None),
            (EntryKind::Untracked, "untracked file.txt".into(), None),
        ]
    );
    assert!(!changes.truncated);
}

#[test]
fn working_tree_is_capped() {
    let mut output = String::new();
    for i in 0..MAX_WORKING_TREE_ENTRIES + 10 {
        write!(output, "? f{i}\0").unwrap();
    }
    let changes = parse_working_tree(output.as_bytes()).unwrap();
    assert_eq!(changes.entries.len(), MAX_WORKING_TREE_ENTRIES);
    assert!(changes.truncated);
}

#[test]
fn comparison_counts_parse_and_reject_noise() {
    assert_eq!(
        parse_counts(b"3\t7\n").unwrap(),
        BranchComparison {
            left_only: 3,
            right_only: 7
        }
    );
    assert_eq!(parse_counts(b"x\ty").unwrap_err(), GitError::InvalidOutput);
    assert_eq!(
        parse_counts(b"1\t2\t3").unwrap_err(),
        GitError::InvalidOutput
    );
}
