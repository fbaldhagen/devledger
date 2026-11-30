use std::str::FromStr;

use super::{BranchRef, CommitRef, EntryTitle, JournalError, Tag};
use crate::common::{Id, Timestamp, UnknownVariant};
use crate::projects::ProjectId;
use crate::repositories::RepositoryId;

/// The largest entry body, in bytes of UTF-8 text.
pub const MAX_BODY_BYTES: usize = 1024 * 1024;

pub type JournalEntryId = Id<JournalEntry>;

/// Whether something in an entry still needs doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FollowUp {
    /// Nothing to follow up (most entries).
    #[default]
    None,
    Open,
    Done,
}

impl FollowUp {
    /// Stable text for persistence.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Open => "open",
            Self::Done => "done",
        }
    }
}

impl FromStr for FollowUp {
    type Err = UnknownVariant;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "none" => Ok(Self::None),
            "open" => Ok(Self::Open),
            "done" => Ok(Self::Done),
            _ => Err(UnknownVariant {
                kind: "follow-up status",
            }),
        }
    }
}

/// What a person typed into the journal editor, before any rule is applied.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EntryInput {
    pub title: String,
    /// Markdown.
    pub body: String,
    pub project: Option<ProjectId>,
    pub repository: Option<RepositoryId>,
    /// Blank means none.
    pub commit: Option<String>,
    /// Blank means none.
    pub branch: Option<String>,
    pub tags: Vec<String>,
    pub follow_up: FollowUp,
}

/// An engineering note: what was done, found, decided or left to do.
///
/// Entries stand on their own; the project, repository, commit and branch
/// they mention are optional context, never required.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntry {
    pub id: JournalEntryId,
    pub title: EntryTitle,
    /// Markdown source. Rendering it safely is the presentation layer's job.
    pub body: String,
    pub project: Option<ProjectId>,
    pub repository: Option<RepositoryId>,
    pub commit: Option<CommitRef>,
    pub branch: Option<BranchRef>,
    pub tags: Vec<Tag>,
    pub follow_up: FollowUp,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// The validated parts of an [`EntryInput`].
struct Content {
    title: EntryTitle,
    body: String,
    project: Option<ProjectId>,
    repository: Option<RepositoryId>,
    commit: Option<CommitRef>,
    branch: Option<BranchRef>,
    tags: Vec<Tag>,
    follow_up: FollowUp,
}

fn blank_is_none(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|text| !text.is_empty())
}

/// Line endings are stored as `\n` whatever the editor produced.
fn normalise_body(body: &str) -> String {
    body.replace("\r\n", "\n").replace('\r', "\n")
}

fn validate(input: &EntryInput) -> Result<Content, JournalError> {
    let body = normalise_body(&input.body);
    if body.contains('\0') {
        return Err(JournalError::BodyNul);
    }
    if body.len() > MAX_BODY_BYTES {
        return Err(JournalError::BodyTooLarge {
            max: MAX_BODY_BYTES,
        });
    }
    Ok(Content {
        title: EntryTitle::new(&input.title)?,
        body,
        project: input.project,
        repository: input.repository,
        commit: blank_is_none(input.commit.as_deref())
            .map(CommitRef::new)
            .transpose()?,
        branch: blank_is_none(input.branch.as_deref())
            .map(BranchRef::new)
            .transpose()?,
        tags: Tag::from_raw(input.tags.iter().map(String::as_str))?,
        follow_up: input.follow_up,
    })
}

impl JournalEntry {
    /// A new entry, created and last changed `now`.
    pub fn create(input: &EntryInput, now: Timestamp) -> Result<Self, JournalError> {
        let content = validate(input)?;
        Ok(Self {
            id: JournalEntryId::generate(),
            title: content.title,
            body: content.body,
            project: content.project,
            repository: content.repository,
            commit: content.commit,
            branch: content.branch,
            tags: content.tags,
            follow_up: content.follow_up,
            created_at: now,
            updated_at: now,
        })
    }

    /// Replaces the entry's content. The id and creation time never change,
    /// and `updated_at` moves only if something really differs, so saving an
    /// unchanged entry does not make it look edited. Returns whether anything
    /// changed. On error the entry is untouched.
    pub fn revise(&mut self, input: &EntryInput, now: Timestamp) -> Result<bool, JournalError> {
        let content = validate(input)?;
        let unchanged = self.title == content.title
            && self.body == content.body
            && self.project == content.project
            && self.repository == content.repository
            && self.commit == content.commit
            && self.branch == content.branch
            && self.tags == content.tags
            && self.follow_up == content.follow_up;
        if unchanged {
            return Ok(false);
        }
        self.title = content.title;
        self.body = content.body;
        self.project = content.project;
        self.repository = content.repository;
        self.commit = content.commit;
        self.branch = content.branch;
        self.tags = content.tags;
        self.follow_up = content.follow_up;
        self.updated_at = now;
        Ok(true)
    }

    /// The entry as editable input (for opening it in the editor).
    #[must_use]
    pub fn to_input(&self) -> EntryInput {
        EntryInput {
            title: self.title.to_string(),
            body: self.body.clone(),
            project: self.project,
            repository: self.repository,
            commit: self.commit.as_ref().map(|c| c.as_str().to_owned()),
            branch: self.branch.as_ref().map(|b| b.as_str().to_owned()),
            tags: self.tags.iter().map(ToString::to_string).collect(),
            follow_up: self.follow_up,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_unix_millis(ms)
    }

    fn input() -> EntryInput {
        EntryInput {
            title: "  Tracked down the flaky test ".to_owned(),
            body: "It was the clock.\r\n\r\nSee `now()`.".to_owned(),
            tags: vec!["Flaky".to_owned(), "#tests".to_owned()],
            commit: Some("ABC1234".to_owned()),
            branch: Some("fix/clock".to_owned()),
            follow_up: FollowUp::Open,
            ..EntryInput::default()
        }
    }

    #[test]
    fn creating_validates_and_canonicalises_everything() {
        let entry = JournalEntry::create(&input(), at(10)).unwrap();
        assert_eq!(entry.title.as_str(), "Tracked down the flaky test");
        assert_eq!(
            entry.body, "It was the clock.\n\nSee `now()`.",
            "line endings are \\n"
        );
        let tags: Vec<_> = entry.tags.iter().map(Tag::as_str).collect();
        assert_eq!(tags, ["flaky", "tests"]);
        assert_eq!(entry.commit.as_ref().unwrap().as_str(), "abc1234");
        assert_eq!(entry.branch.as_ref().unwrap().as_str(), "fix/clock");
        assert_eq!((entry.created_at, entry.updated_at), (at(10), at(10)));
    }

    #[test]
    fn an_entry_needs_only_a_title() {
        let bare = EntryInput {
            title: "Just a thought".to_owned(),
            ..EntryInput::default()
        };
        let entry = JournalEntry::create(&bare, at(1)).unwrap();
        assert_eq!(entry.body, "");
        assert!(entry.project.is_none() && entry.repository.is_none());
        assert!(entry.commit.is_none() && entry.branch.is_none() && entry.tags.is_empty());
        assert_eq!(entry.follow_up, FollowUp::None);
    }

    #[test]
    fn blank_optional_fields_mean_none_and_bad_ones_are_refused() {
        let mut blank = input();
        blank.commit = Some("   ".to_owned());
        blank.branch = Some(String::new());
        let entry = JournalEntry::create(&blank, at(1)).unwrap();
        assert!(entry.commit.is_none() && entry.branch.is_none());

        let mut bad = input();
        bad.commit = Some("not-hex".to_owned());
        assert_eq!(
            JournalEntry::create(&bad, at(1)),
            Err(JournalError::InvalidCommit)
        );
        let mut bad = input();
        bad.branch = Some("--exec=x".to_owned());
        assert_eq!(
            JournalEntry::create(&bad, at(1)),
            Err(JournalError::InvalidBranch)
        );
    }

    #[test]
    fn titles_bodies_and_tags_have_limits() {
        let mut empty = input();
        empty.title = "  ".to_owned();
        assert_eq!(
            JournalEntry::create(&empty, at(1)),
            Err(JournalError::EmptyTitle)
        );

        let mut nul = input();
        nul.body = "a\0b".to_owned();
        assert_eq!(
            JournalEntry::create(&nul, at(1)),
            Err(JournalError::BodyNul)
        );

        let mut huge = input();
        huge.body = "x".repeat(MAX_BODY_BYTES + 1);
        assert!(matches!(
            JournalEntry::create(&huge, at(1)),
            Err(JournalError::BodyTooLarge { .. })
        ));
        huge.body = "x".repeat(MAX_BODY_BYTES);
        assert!(JournalEntry::create(&huge, at(1)).is_ok());

        let mut tags = input();
        tags.tags = (0..21).map(|n| format!("t{n}")).collect();
        assert!(matches!(
            JournalEntry::create(&tags, at(1)),
            Err(JournalError::TooManyTags { .. })
        ));
    }

    #[test]
    fn revising_keeps_identity_and_moves_the_edit_time_only_on_a_real_change() {
        let mut entry = JournalEntry::create(&input(), at(10)).unwrap();
        let id = entry.id;

        // The editor round trip changes nothing.
        assert_eq!(entry.revise(&entry.to_input(), at(99)), Ok(false));
        assert_eq!(entry.updated_at, at(10));

        let mut edited = entry.to_input();
        edited.follow_up = FollowUp::Done;
        assert_eq!(entry.revise(&edited, at(50)), Ok(true));
        assert_eq!(
            (entry.id, entry.created_at, entry.updated_at),
            (id, at(10), at(50))
        );
        assert_eq!(entry.follow_up, FollowUp::Done);
    }

    #[test]
    fn a_rejected_revision_changes_nothing() {
        let mut entry = JournalEntry::create(&input(), at(10)).unwrap();
        let before = entry.clone();
        let mut bad = entry.to_input();
        bad.title = String::new();
        bad.body = "changed".to_owned();
        assert_eq!(entry.revise(&bad, at(20)), Err(JournalError::EmptyTitle));
        assert_eq!(entry, before);
    }

    #[test]
    fn follow_up_round_trips_through_text() {
        for status in [FollowUp::None, FollowUp::Open, FollowUp::Done] {
            assert_eq!(status.as_str().parse(), Ok(status));
        }
        assert!("later".parse::<FollowUp>().is_err());
    }
}
