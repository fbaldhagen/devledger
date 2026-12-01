use std::num::NonZeroU32;

use super::{DecisionError, DecisionStatus, DecisionTitle, TextField};
use crate::common::{Id, Timestamp};
use crate::journal::JournalEntryId;
use crate::projects::ProjectId;
use crate::repositories::RepositoryId;

/// The largest any one of a decision's five texts can be, in bytes of UTF-8.
pub const MAX_TEXT_BYTES: usize = 256 * 1024;

/// The most journal entries one decision can link to.
pub const MAX_RELATED_ENTRIES: usize = 50;

pub type DecisionId = Id<Decision>;

/// A decision's running number within its project ("ADR 7").
///
/// Numbers start at 1, are assigned when the decision is created and are never
/// reused, even after the decision is deleted. They are only unique within a
/// project: two projects each have an "ADR 1".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DecisionNumber(NonZeroU32);

impl DecisionNumber {
    /// The first number in every project.
    pub const FIRST: Self = Self(NonZeroU32::MIN);

    /// `None` for zero, which is not a number a decision can have.
    #[must_use]
    pub const fn new(value: u32) -> Option<Self> {
        match NonZeroU32::new(value) {
            Some(number) => Some(Self(number)),
            None => None,
        }
    }

    #[must_use]
    pub const fn get(self) -> u32 {
        self.0.get()
    }

    /// The number after this one, or `None` at the end of the range.
    #[must_use]
    pub fn next(self) -> Option<Self> {
        self.get().checked_add(1).and_then(Self::new)
    }
}

impl std::fmt::Display for DecisionNumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.get())
    }
}

/// What a person typed into the decision editor, before any rule is applied.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DecisionInput {
    pub title: String,
    /// Markdown.
    pub context: String,
    /// Markdown.
    pub decision: String,
    /// Markdown.
    pub rationale: String,
    /// Markdown.
    pub alternatives: String,
    /// Markdown.
    pub consequences: String,
    pub status: DecisionStatus,
    /// Required, but optional here so that "no project chosen" is an error
    /// the person can be told about rather than something the editor cannot
    /// express.
    pub project: Option<ProjectId>,
    pub repository: Option<RepositoryId>,
    /// The decision that replaced this one. Only with `Superseded`.
    pub superseded_by: Option<DecisionId>,
    /// Journal entries this decision is linked to, in the order chosen.
    pub related_entries: Vec<JournalEntryId>,
}

impl DecisionInput {
    #[must_use]
    pub fn text(&self, field: TextField) -> &str {
        match field {
            TextField::Context => &self.context,
            TextField::Decision => &self.decision,
            TextField::Rationale => &self.rationale,
            TextField::Alternatives => &self.alternatives,
            TextField::Consequences => &self.consequences,
        }
    }

    pub fn set_text(&mut self, field: TextField, value: String) {
        *match field {
            TextField::Context => &mut self.context,
            TextField::Decision => &mut self.decision,
            TextField::Rationale => &mut self.rationale,
            TextField::Alternatives => &mut self.alternatives,
            TextField::Consequences => &mut self.consequences,
        } = value;
    }
}

/// An architectural decision record.
///
/// Distinct from a journal entry: it is structured, has a status, and belongs
/// to exactly one project for its whole life. It can link to journal entries
/// but never depends on them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub id: DecisionId,
    pub number: DecisionNumber,
    pub title: DecisionTitle,
    /// Markdown source of each text; rendering it safely is the presentation
    /// layer's job. [`Decision::text`] reads them by [`TextField`].
    pub context: String,
    pub decision: String,
    pub rationale: String,
    pub alternatives: String,
    pub consequences: String,
    pub status: DecisionStatus,
    pub project: ProjectId,
    pub repository: Option<RepositoryId>,
    pub superseded_by: Option<DecisionId>,
    pub related_entries: Vec<JournalEntryId>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// The validated parts of a [`DecisionInput`].
struct Content {
    title: DecisionTitle,
    texts: [String; 5],
    status: DecisionStatus,
    project: ProjectId,
    repository: Option<RepositoryId>,
    superseded_by: Option<DecisionId>,
    related_entries: Vec<JournalEntryId>,
}

/// Line endings are stored as `\n` whatever the editor produced.
fn normalise(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn validate(input: &DecisionInput, own_id: Option<DecisionId>) -> Result<Content, DecisionError> {
    let title = DecisionTitle::new(&input.title)?;
    let project = input.project.ok_or(DecisionError::MissingProject)?;

    let mut texts: [String; 5] = Default::default();
    for (slot, field) in texts.iter_mut().zip(TextField::ALL) {
        let text = normalise(input.text(field));
        if text.contains('\0') {
            return Err(DecisionError::TextNul { field });
        }
        if text.len() > MAX_TEXT_BYTES {
            return Err(DecisionError::TextTooLarge {
                field,
                max: MAX_TEXT_BYTES,
            });
        }
        *slot = text;
    }

    if let Some(replacement) = input.superseded_by {
        if input.status != DecisionStatus::Superseded {
            return Err(DecisionError::ReplacementNeedsSupersededStatus);
        }
        if Some(replacement) == own_id {
            return Err(DecisionError::ReplacesItself);
        }
    }

    // The same entry chosen twice is one link.
    let mut related_entries: Vec<JournalEntryId> = Vec::with_capacity(input.related_entries.len());
    for entry in &input.related_entries {
        if !related_entries.contains(entry) {
            related_entries.push(*entry);
        }
    }
    if related_entries.len() > MAX_RELATED_ENTRIES {
        return Err(DecisionError::TooManyRelatedEntries {
            max: MAX_RELATED_ENTRIES,
        });
    }

    Ok(Content {
        title,
        texts,
        status: input.status,
        project,
        repository: input.repository,
        superseded_by: input.superseded_by,
        related_entries,
    })
}

impl Decision {
    /// A new decision with the given running `number`, created and last
    /// changed `now`. The caller obtains the number from the store.
    pub fn create(
        input: &DecisionInput,
        number: DecisionNumber,
        now: Timestamp,
    ) -> Result<Self, DecisionError> {
        let valid = validate(input, None)?;
        let [context, decision, rationale, alternatives, consequences] = valid.texts;
        Ok(Self {
            id: DecisionId::generate(),
            number,
            title: valid.title,
            context,
            decision,
            rationale,
            alternatives,
            consequences,
            status: valid.status,
            project: valid.project,
            repository: valid.repository,
            superseded_by: valid.superseded_by,
            related_entries: valid.related_entries,
            created_at: now,
            updated_at: now,
        })
    }

    #[must_use]
    pub fn text(&self, field: TextField) -> &str {
        match field {
            TextField::Context => &self.context,
            TextField::Decision => &self.decision,
            TextField::Rationale => &self.rationale,
            TextField::Alternatives => &self.alternatives,
            TextField::Consequences => &self.consequences,
        }
    }

    /// Replaces the decision's content. The id, number, project and creation
    /// time never change (a different project would make the number
    /// meaningless), and `updated_at` moves only if something really differs.
    /// Returns whether anything changed. On error the decision is untouched.
    pub fn revise(&mut self, input: &DecisionInput, now: Timestamp) -> Result<bool, DecisionError> {
        let valid = validate(input, Some(self.id))?;
        if valid.project != self.project {
            return Err(DecisionError::ProjectCannotChange);
        }
        let [context, decision, rationale, alternatives, consequences] = valid.texts;
        let unchanged = self.title == valid.title
            && self.context == context
            && self.decision == decision
            && self.rationale == rationale
            && self.alternatives == alternatives
            && self.consequences == consequences
            && self.status == valid.status
            && self.repository == valid.repository
            && self.superseded_by == valid.superseded_by
            && self.related_entries == valid.related_entries;
        if unchanged {
            return Ok(false);
        }
        self.title = valid.title;
        self.context = context;
        self.decision = decision;
        self.rationale = rationale;
        self.alternatives = alternatives;
        self.consequences = consequences;
        self.status = valid.status;
        self.repository = valid.repository;
        self.superseded_by = valid.superseded_by;
        self.related_entries = valid.related_entries;
        self.updated_at = now;
        Ok(true)
    }

    /// The decision as editable input (for opening it in the editor).
    #[must_use]
    pub fn to_input(&self) -> DecisionInput {
        DecisionInput {
            title: self.title.to_string(),
            context: self.context.clone(),
            decision: self.decision.clone(),
            rationale: self.rationale.clone(),
            alternatives: self.alternatives.clone(),
            consequences: self.consequences.clone(),
            status: self.status,
            project: Some(self.project),
            repository: self.repository,
            superseded_by: self.superseded_by,
            related_entries: self.related_entries.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_unix_millis(ms)
    }

    fn number(n: u32) -> DecisionNumber {
        DecisionNumber::new(n).unwrap()
    }

    fn input() -> DecisionInput {
        DecisionInput {
            title: "  Use SQLite for local storage ".to_owned(),
            context: "We need\r\npersistence.".to_owned(),
            decision: "Use SQLite.".to_owned(),
            rationale: "It is embedded.".to_owned(),
            alternatives: "- Postgres\n- Files".to_owned(),
            consequences: "Single writer.".to_owned(),
            status: DecisionStatus::Accepted,
            project: Some(ProjectId::generate()),
            ..DecisionInput::default()
        }
    }

    #[test]
    fn numbers_start_at_one_and_have_no_zero() {
        assert_eq!(DecisionNumber::FIRST.get(), 1);
        assert!(DecisionNumber::new(0).is_none());
        assert_eq!(number(7).next(), Some(number(8)));
        assert_eq!(DecisionNumber::new(u32::MAX).unwrap().next(), None);
        assert_eq!(number(12).to_string(), "12");
    }

    #[test]
    fn creating_validates_and_canonicalises_everything() {
        let decision = Decision::create(&input(), number(3), at(10)).unwrap();
        assert_eq!(decision.title.as_str(), "Use SQLite for local storage");
        assert_eq!(decision.number, number(3));
        assert_eq!(
            decision.text(TextField::Context),
            "We need\npersistence.",
            "line endings are \\n"
        );
        assert_eq!(
            decision.text(TextField::Alternatives),
            "- Postgres\n- Files"
        );
        assert_eq!(decision.status, DecisionStatus::Accepted);
        assert_eq!((decision.created_at, decision.updated_at), (at(10), at(10)));
    }

    #[test]
    fn a_decision_needs_only_a_title_and_a_project() {
        let bare = DecisionInput {
            title: "Undecided".to_owned(),
            project: Some(ProjectId::generate()),
            ..DecisionInput::default()
        };
        let decision = Decision::create(&bare, DecisionNumber::FIRST, at(1)).unwrap();
        assert_eq!(decision.status, DecisionStatus::Proposed);
        for field in TextField::ALL {
            assert_eq!(decision.text(field), "");
        }
        assert!(decision.repository.is_none() && decision.related_entries.is_empty());
    }

    #[test]
    fn a_project_is_required() {
        let mut orphan = input();
        orphan.project = None;
        assert_eq!(
            Decision::create(&orphan, number(1), at(1)),
            Err(DecisionError::MissingProject)
        );
    }

    #[test]
    fn titles_are_validated_first_so_the_message_matches_the_first_field() {
        let mut bad = input();
        bad.title = "  ".to_owned();
        bad.project = None;
        assert_eq!(
            Decision::create(&bad, number(1), at(1)),
            Err(DecisionError::EmptyTitle)
        );
    }

    #[test]
    fn every_text_has_its_own_limit_and_error() {
        for field in TextField::ALL {
            let mut nul = input();
            nul.set_text(field, "a\0b".to_owned());
            assert_eq!(
                Decision::create(&nul, number(1), at(1)),
                Err(DecisionError::TextNul { field })
            );

            let mut huge = input();
            huge.set_text(field, "x".repeat(MAX_TEXT_BYTES + 1));
            assert_eq!(
                Decision::create(&huge, number(1), at(1)),
                Err(DecisionError::TextTooLarge {
                    field,
                    max: MAX_TEXT_BYTES
                })
            );
            huge.set_text(field, "x".repeat(MAX_TEXT_BYTES));
            assert!(Decision::create(&huge, number(1), at(1)).is_ok(), "{field}");
        }
    }

    #[test]
    fn a_replacement_can_only_be_named_by_a_superseded_decision() {
        let mut named = input();
        named.superseded_by = Some(DecisionId::generate());
        for status in [
            DecisionStatus::Proposed,
            DecisionStatus::Accepted,
            DecisionStatus::Deprecated,
        ] {
            named.status = status;
            assert_eq!(
                Decision::create(&named, number(1), at(1)),
                Err(DecisionError::ReplacementNeedsSupersededStatus),
                "{status:?}"
            );
        }
        named.status = DecisionStatus::Superseded;
        assert!(Decision::create(&named, number(1), at(1)).is_ok());

        // Superseded without a named replacement is fine: the replacement may
        // be recorded somewhere else.
        named.superseded_by = None;
        assert!(Decision::create(&named, number(1), at(1)).is_ok());
    }

    #[test]
    fn a_decision_cannot_replace_itself() {
        let mut decision = Decision::create(&input(), number(1), at(1)).unwrap();
        let mut edited = decision.to_input();
        edited.status = DecisionStatus::Superseded;
        edited.superseded_by = Some(decision.id);
        let before = decision.clone();
        assert_eq!(
            decision.revise(&edited, at(2)),
            Err(DecisionError::ReplacesItself)
        );
        assert_eq!(decision, before);
    }

    #[test]
    fn related_entries_are_deduplicated_in_order_and_capped() {
        let (a, b) = (JournalEntryId::generate(), JournalEntryId::generate());
        let mut linked = input();
        linked.related_entries = vec![b, a, b, a];
        let decision = Decision::create(&linked, number(1), at(1)).unwrap();
        assert_eq!(decision.related_entries, [b, a]);

        let mut many = input();
        many.related_entries = (0..=MAX_RELATED_ENTRIES)
            .map(|_| JournalEntryId::generate())
            .collect();
        assert_eq!(
            Decision::create(&many, number(1), at(1)),
            Err(DecisionError::TooManyRelatedEntries {
                max: MAX_RELATED_ENTRIES
            })
        );
        many.related_entries.pop();
        assert!(Decision::create(&many, number(1), at(1)).is_ok());
    }

    #[test]
    fn revising_keeps_identity_and_moves_the_edit_time_only_on_a_real_change() {
        let mut decision = Decision::create(&input(), number(4), at(10)).unwrap();
        let (id, project) = (decision.id, decision.project);

        // The editor round trip changes nothing.
        assert_eq!(decision.revise(&decision.to_input(), at(99)), Ok(false));
        assert_eq!(decision.updated_at, at(10));

        let mut edited = decision.to_input();
        edited.status = DecisionStatus::Deprecated;
        edited.consequences = "Changed my mind.".to_owned();
        assert_eq!(decision.revise(&edited, at(50)), Ok(true));
        assert_eq!(
            (
                decision.id,
                decision.number,
                decision.project,
                decision.created_at
            ),
            (id, number(4), project, at(10))
        );
        assert_eq!(decision.updated_at, at(50));
        assert_eq!(decision.status, DecisionStatus::Deprecated);
        assert_eq!(decision.text(TextField::Consequences), "Changed my mind.");
    }

    #[test]
    fn only_a_changed_text_counts_as_a_change() {
        // Each field on its own must move the edit time (mutation guard for
        // the `unchanged` comparison).
        let base = Decision::create(&input(), number(1), at(10)).unwrap();
        let edits: [fn(&mut DecisionInput); 9] = [
            |i| i.title = "Other".to_owned(),
            |i| i.context.push('!'),
            |i| i.decision.push('!'),
            |i| i.rationale.push('!'),
            |i| i.alternatives.push('!'),
            |i| i.consequences.push('!'),
            |i| i.status = DecisionStatus::Proposed,
            |i| i.repository = Some(RepositoryId::generate()),
            |i| i.related_entries = vec![JournalEntryId::generate()],
        ];
        for (index, edit) in edits.iter().enumerate() {
            let mut decision = base.clone();
            let mut changed = decision.to_input();
            edit(&mut changed);
            assert_eq!(decision.revise(&changed, at(20)), Ok(true), "edit {index}");
            assert_eq!(decision.updated_at, at(20), "edit {index}");
        }
        let mut decision = base.clone();
        let mut changed = decision.to_input();
        changed.status = DecisionStatus::Superseded;
        changed.superseded_by = Some(DecisionId::generate());
        assert_eq!(decision.revise(&changed, at(20)), Ok(true));
    }

    #[test]
    fn the_project_cannot_be_changed_or_removed() {
        let mut decision = Decision::create(&input(), number(1), at(10)).unwrap();
        let before = decision.clone();

        let mut moved = decision.to_input();
        moved.project = Some(ProjectId::generate());
        assert_eq!(
            decision.revise(&moved, at(20)),
            Err(DecisionError::ProjectCannotChange)
        );

        let mut removed = decision.to_input();
        removed.project = None;
        assert_eq!(
            decision.revise(&removed, at(20)),
            Err(DecisionError::MissingProject)
        );
        assert_eq!(decision, before);
    }

    #[test]
    fn a_rejected_revision_changes_nothing() {
        let mut decision = Decision::create(&input(), number(1), at(10)).unwrap();
        let before = decision.clone();
        let mut bad = decision.to_input();
        bad.title = String::new();
        bad.context = "changed".to_owned();
        assert_eq!(
            decision.revise(&bad, at(20)),
            Err(DecisionError::EmptyTitle)
        );
        assert_eq!(decision, before);
    }

    #[test]
    fn text_accessors_cover_every_field_without_mixing_them_up() {
        let mut distinct = DecisionInput::default();
        for (index, field) in TextField::ALL.into_iter().enumerate() {
            distinct.set_text(field, format!("text {index}"));
        }
        distinct.title = "T".to_owned();
        distinct.project = Some(ProjectId::generate());
        let decision = Decision::create(&distinct, number(1), at(1)).unwrap();
        for (index, field) in TextField::ALL.into_iter().enumerate() {
            assert_eq!(distinct.text(field), format!("text {index}"));
            assert_eq!(decision.text(field), format!("text {index}"), "{field}");
        }
    }
}
