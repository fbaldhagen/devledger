//! The wording and starting values for the links between the Git Explorer,
//! the journal, decisions and next actions (pure logic).
//!
//! Nothing here touches GTK. Times are formatted by a function the caller
//! passes in.

use devledger_application::ports::{DecisionSummary, EntrySummary, HistorySelection};
use devledger_domain::common::Timestamp;
use devledger_domain::journal::{EntryInput, FollowUp};
use devledger_domain::repositories::RepositoryId;

use crate::decisions::status_label;
use crate::text::count;

/// A decision that mentions a journal entry, as the two lines of a link:
/// "ADR 3 · Use SQLite" and "Apollo · Accepted".
#[must_use]
pub fn decision_mention(summary: &DecisionSummary, project: &str) -> (String, String) {
    (
        format!("ADR {} · {}", summary.number, summary.title),
        format!("{project} · {}", status_label(summary.status)),
    )
}

/// The heading above the decisions that mention an entry. The list is not
/// shown at all when there are none.
#[must_use]
pub fn mentions_heading(decisions: usize) -> String {
    match decisions {
        1 => "Mentioned in 1 decision".to_owned(),
        n => format!("Mentioned in {n} decisions"),
    }
}

/// The heading above the notes about a commit.
#[must_use]
pub fn notes_heading(notes: usize) -> String {
    match notes {
        0 => "No notes about this commit yet".to_owned(),
        n => format!(
            "{} about this commit",
            count(u32::try_from(n).unwrap_or(u32::MAX), "note")
        ),
    }
}

/// A note about a commit, as the two lines of a link.
#[must_use]
pub fn note_link(note: &EntrySummary, time: &dyn Fn(Timestamp) -> String) -> (String, String) {
    let mut detail = time(note.updated_at);
    match note.follow_up {
        FollowUp::Open => detail.push_str(" · Follow-up open"),
        FollowUp::Done => detail.push_str(" · Follow-up done"),
        FollowUp::None => {}
    }
    (note.title.to_string(), detail)
}

/// The branch a note written from the explorer should name: the local or
/// remote-tracking branch being looked at. Tags, other refs and "All
/// branches" name none, because the commit may belong to several.
#[must_use]
pub fn branch_of_selection(selection: &HistorySelection) -> Option<String> {
    let HistorySelection::Ref(full_name) = selection else {
        return None;
    };
    let name = full_name
        .strip_prefix("refs/heads/")
        .or_else(|| full_name.strip_prefix("refs/remotes/"))?;
    (!name.is_empty()).then(|| name.to_owned())
}

/// What the journal editor starts with for a note written about `commit`
/// (a full hash). The full hash is kept; a note is found again from the
/// commit by being a prefix of it, and the reader shows it abbreviated.
#[must_use]
pub fn note_about_commit(
    repository: Option<RepositoryId>,
    commit: &str,
    selection: &HistorySelection,
) -> EntryInput {
    EntryInput {
        repository,
        commit: Some(commit.to_owned()),
        branch: branch_of_selection(selection),
        ..EntryInput::default()
    }
}

#[cfg(test)]
mod tests {
    use devledger_domain::decisions::{DecisionNumber, DecisionStatus, DecisionTitle};
    use devledger_domain::journal::{EntryTitle, JournalEntryId};
    use devledger_domain::projects::ProjectId;

    use super::*;

    fn time(t: Timestamp) -> String {
        format!("T{}", t.unix_millis())
    }

    fn summary(number: u32, status: DecisionStatus) -> DecisionSummary {
        DecisionSummary {
            id: devledger_domain::decisions::DecisionId::generate(),
            project: ProjectId::generate(),
            number: DecisionNumber::new(number).unwrap(),
            title: DecisionTitle::new("Use SQLite").unwrap(),
            status,
        }
    }

    fn note(follow_up: FollowUp) -> EntrySummary {
        EntrySummary {
            id: JournalEntryId::generate(),
            title: EntryTitle::new("Why it broke").unwrap(),
            follow_up,
            updated_at: Timestamp::from_unix_millis(7),
        }
    }

    #[test]
    fn a_mention_names_the_decision_its_project_and_status() {
        let (title, detail) = decision_mention(&summary(3, DecisionStatus::Superseded), "Apollo");
        assert_eq!(title, "ADR 3 · Use SQLite");
        assert_eq!(detail, "Apollo · Superseded");
    }

    #[test]
    fn the_headings_count_correctly() {
        assert_eq!(mentions_heading(1), "Mentioned in 1 decision");
        assert_eq!(mentions_heading(4), "Mentioned in 4 decisions");
        assert_eq!(notes_heading(0), "No notes about this commit yet");
        assert_eq!(notes_heading(1), "1 note about this commit");
        assert_eq!(notes_heading(3), "3 notes about this commit");
    }

    #[test]
    fn a_note_link_shows_the_time_and_only_a_real_follow_up() {
        assert_eq!(
            note_link(&note(FollowUp::None), &time),
            ("Why it broke".to_owned(), "T7".to_owned())
        );
        assert_eq!(
            note_link(&note(FollowUp::Open), &time).1,
            "T7 · Follow-up open"
        );
        assert_eq!(
            note_link(&note(FollowUp::Done), &time).1,
            "T7 · Follow-up done"
        );
    }

    #[test]
    fn only_a_looked_at_branch_is_named_by_a_new_note() {
        let named = |s: &str| branch_of_selection(&HistorySelection::Ref(s.to_owned()));
        assert_eq!(named("refs/heads/feature/x").as_deref(), Some("feature/x"));
        assert_eq!(
            named("refs/remotes/origin/main").as_deref(),
            Some("origin/main")
        );
        assert_eq!(named("refs/tags/v1"), None);
        assert_eq!(named("refs/heads/"), None);
        assert_eq!(named("HEAD"), None);
        assert_eq!(
            branch_of_selection(&HistorySelection::AllRefs { include_head: true }),
            None
        );
    }

    #[test]
    fn a_new_note_starts_with_the_repository_commit_and_branch_and_nothing_else() {
        let repository = RepositoryId::generate();
        let hash = "0123456789abcdef0123456789abcdef01234567";
        let input = note_about_commit(
            Some(repository),
            hash,
            &HistorySelection::Ref("refs/heads/main".to_owned()),
        );
        assert_eq!(input.repository, Some(repository));
        assert_eq!(input.commit.as_deref(), Some(hash));
        assert_eq!(input.branch.as_deref(), Some("main"));
        assert!(input.title.is_empty() && input.body.is_empty() && input.tags.is_empty());
        assert_eq!(input.project, None);
        assert_eq!(input.follow_up, FollowUp::None);

        let loose = note_about_commit(
            None,
            hash,
            &HistorySelection::AllRefs { include_head: true },
        );
        assert_eq!((loose.repository, loose.branch), (None, None));
    }
}
