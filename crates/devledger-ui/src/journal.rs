//! What the journal list shows and how tags are suggested (pure logic).
//!
//! Nothing here touches GTK. Times are formatted by a function the caller
//! passes in.

use std::fmt::Write as _;

use devledger_application::ports::TagCount;
use devledger_domain::common::Timestamp;
use devledger_domain::journal::{FollowUp, JournalEntry, Tag};

/// How many tags a list row names before saying "+n".
const TAGS_IN_ROW: usize = 3;

/// Which entries to show by their follow-up status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FollowUpFilter {
    #[default]
    Any,
    Open,
    Done,
}

/// What the person asked to see.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Filter {
    pub tag: Option<Tag>,
    pub follow_up: FollowUpFilter,
}

impl Filter {
    #[must_use]
    pub fn matches(&self, entry: &JournalEntry) -> bool {
        let tag = self
            .tag
            .as_ref()
            .is_none_or(|wanted| entry.tags.contains(wanted));
        let follow_up = match self.follow_up {
            FollowUpFilter::Any => true,
            FollowUpFilter::Open => entry.follow_up == FollowUp::Open,
            FollowUpFilter::Done => entry.follow_up == FollowUp::Done,
        };
        tag && follow_up
    }
}

#[must_use]
pub const fn follow_up_label(status: FollowUp) -> &'static str {
    match status {
        FollowUp::None => "No follow-up",
        FollowUp::Open => "Follow-up open",
        FollowUp::Done => "Follow-up done",
    }
}

/// The second line of a list row: when it last changed, whether something is
/// left to do, and its tags.
#[must_use]
pub fn row_subtitle(entry: &JournalEntry, time: &dyn Fn(Timestamp) -> String) -> String {
    let mut parts = vec![time(entry.updated_at)];
    match entry.follow_up {
        FollowUp::Open => parts.push("Follow-up open".to_owned()),
        FollowUp::Done => parts.push("Follow-up done".to_owned()),
        FollowUp::None => {}
    }
    if !entry.tags.is_empty() {
        let shown: Vec<String> = entry
            .tags
            .iter()
            .take(TAGS_IN_ROW)
            .map(|tag| format!("#{tag}"))
            .collect();
        let hidden = entry.tags.len().saturating_sub(TAGS_IN_ROW);
        let mut text = shown.join(" ");
        if hidden > 0 {
            let _ = write!(text, " +{hidden}");
        }
        parts.push(text);
    }
    parts.join(" · ")
}

/// The lower-case text the list's search box matches: title, body and tags.
#[must_use]
pub fn search_text(entry: &JournalEntry) -> String {
    let tags: Vec<&str> = entry.tags.iter().map(Tag::as_str).collect();
    format!("{} {} {}", entry.title, entry.body, tags.join(" ")).to_lowercase()
}

/// Facts about an entry for its detail pane. Names of the linked project and
/// repository are passed in (they may no longer exist).
#[must_use]
pub fn meta_lines(
    entry: &JournalEntry,
    project: Option<&str>,
    repository: Option<&str>,
    time: &dyn Fn(Timestamp) -> String,
) -> Vec<String> {
    let mut lines = vec![format!("Created {}", time(entry.created_at))];
    if entry.updated_at != entry.created_at {
        lines.push(format!("Last changed {}", time(entry.updated_at)));
    }
    if let Some(name) = project {
        lines.push(format!("Project: {name}"));
    }
    if let Some(name) = repository {
        lines.push(format!("Repository: {name}"));
    }
    if let Some(branch) = &entry.branch {
        lines.push(format!("Branch: {}", branch.as_str()));
    }
    if let Some(commit) = &entry.commit {
        let short: String = commit.as_str().chars().take(12).collect();
        lines.push(format!("Commit: {short}"));
    }
    if entry.follow_up != FollowUp::None {
        lines.push(follow_up_label(entry.follow_up).to_owned());
    }
    lines
}

/// Splits what was typed into the tags box into separate raw tags.
#[must_use]
pub fn split_tags(raw: &str) -> Vec<String> {
    raw.split([',', '\n'])
        .map(str::trim)
        .filter(|piece| !piece.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The piece being typed: everything after the last comma or newline.
fn current_token(typed: &str) -> &str {
    typed.rsplit([',', '\n']).next().unwrap_or("")
}

fn fold(text: &str) -> String {
    text.trim()
        .trim_start_matches('#')
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
}

/// Existing tags worth offering for what has been typed so far: those that
/// start with the piece being typed (then those that contain it), most used
/// first, leaving out tags already in the box.
#[must_use]
pub fn suggest_tags(typed: &str, known: &[TagCount], limit: usize) -> Vec<String> {
    let token = fold(current_token(typed));
    let chosen: Vec<String> = typed
        .rsplit_once([',', '\n'])
        .map_or("", |(before, _)| before)
        .split([',', '\n'])
        .map(fold)
        .filter(|tag| !tag.is_empty())
        .collect();
    let available = || {
        known
            .iter()
            .map(|c| c.tag.as_str())
            .filter(|tag| !chosen.iter().any(|c| c == tag))
    };
    let mut found: Vec<String> = available()
        .filter(|tag| tag.starts_with(&token))
        .map(str::to_owned)
        .collect();
    if !token.is_empty() {
        found.extend(
            available()
                .filter(|tag| !tag.starts_with(&token) && tag.contains(&token))
                .map(str::to_owned),
        );
    }
    found.truncate(limit);
    found
}

/// The tags box after choosing `tag`: it replaces the piece being typed and
/// leaves the cursor ready for the next one.
#[must_use]
pub fn complete_tag(typed: &str, tag: &str) -> String {
    let before = typed
        .rsplit_once([',', '\n'])
        .map_or("", |(before, _)| before)
        .trim_end();
    if before.is_empty() {
        format!("{tag}, ")
    } else {
        format!("{before}, {tag}, ")
    }
}

#[cfg(test)]
mod tests {
    use devledger_domain::journal::EntryInput;

    use super::*;

    fn at(secs: i64) -> Timestamp {
        Timestamp::from_unix_millis(secs * 1000)
    }

    fn clock(t: Timestamp) -> String {
        format!("T{}", t.unix_millis() / 1000)
    }

    fn entry(title: &str, body: &str, tags: &[&str], follow_up: FollowUp) -> JournalEntry {
        JournalEntry::create(
            &EntryInput {
                title: title.to_owned(),
                body: body.to_owned(),
                tags: tags.iter().map(|t| (*t).to_owned()).collect(),
                follow_up,
                ..EntryInput::default()
            },
            at(100),
        )
        .unwrap()
    }

    fn known(tags: &[(&str, u32)]) -> Vec<TagCount> {
        tags.iter()
            .map(|(tag, entries)| TagCount {
                tag: Tag::new(tag).unwrap(),
                entries: *entries,
            })
            .collect()
    }

    #[test]
    fn the_filter_combines_tag_and_follow_up() {
        let open_rust = entry("a", "", &["rust"], FollowUp::Open);
        let done_rust = entry("b", "", &["rust"], FollowUp::Done);
        let open_go = entry("c", "", &["go"], FollowUp::Open);
        let plain = entry("d", "", &[], FollowUp::None);

        let any = Filter::default();
        assert!(
            [&open_rust, &done_rust, &open_go, &plain]
                .iter()
                .all(|e| any.matches(e))
        );

        let rust = Filter {
            tag: Some(Tag::new("Rust").unwrap()),
            ..Filter::default()
        };
        assert!(rust.matches(&open_rust) && rust.matches(&done_rust));
        assert!(!rust.matches(&open_go) && !rust.matches(&plain));

        let open = Filter {
            follow_up: FollowUpFilter::Open,
            ..Filter::default()
        };
        assert!(open.matches(&open_rust) && open.matches(&open_go));
        assert!(!open.matches(&done_rust) && !open.matches(&plain));

        let both = Filter {
            tag: rust.tag.clone(),
            follow_up: FollowUpFilter::Done,
        };
        assert!(both.matches(&done_rust));
        assert!(!both.matches(&open_rust));
    }

    #[test]
    fn rows_show_time_follow_up_and_a_few_tags() {
        let plain = entry("x", "", &[], FollowUp::None);
        assert_eq!(row_subtitle(&plain, &clock), "T100");

        let busy = entry("x", "", &["a", "b", "c", "d", "e"], FollowUp::Open);
        assert_eq!(
            row_subtitle(&busy, &clock),
            "T100 · Follow-up open · #a #b #c +2"
        );

        let done = entry("x", "", &["a"], FollowUp::Done);
        assert_eq!(row_subtitle(&done, &clock), "T100 · Follow-up done · #a");
    }

    #[test]
    fn search_covers_title_body_and_tags_ignoring_case() {
        let e = entry("Flaky Test", "It was the CLOCK", &["Tests"], FollowUp::None);
        let text = search_text(&e);
        for needle in ["flaky", "clock", "tests"] {
            assert!(text.contains(needle), "{needle}");
        }
        assert_eq!(text, text.to_lowercase());
    }

    #[test]
    fn details_name_only_what_is_there() {
        let mut e = entry("x", "", &[], FollowUp::None);
        assert_eq!(meta_lines(&e, None, None, &clock), ["Created T100"]);

        e.updated_at = at(200);
        e.follow_up = FollowUp::Open;
        let mut input = e.to_input();
        input.commit = Some("abcdef1234567890".to_owned());
        input.branch = Some("fix/it".to_owned());
        e.revise(&input, at(200)).unwrap();
        assert_eq!(
            meta_lines(&e, Some("Apollo"), Some("moon"), &clock),
            [
                "Created T100",
                "Last changed T200",
                "Project: Apollo",
                "Repository: moon",
                "Branch: fix/it",
                "Commit: abcdef123456",
                "Follow-up open",
            ]
        );
    }

    #[test]
    fn the_tags_box_splits_on_commas_and_newlines() {
        assert_eq!(split_tags(" a, b ,, c\nd , "), ["a", "b", "c", "d"]);
        assert!(split_tags(" , \n ").is_empty());
    }

    #[test]
    fn suggestions_follow_what_is_being_typed() {
        let tags = known(&[
            ("rust", 9),
            ("rustfmt", 2),
            ("bug", 5),
            ("trust", 1),
            ("perf", 3),
        ]);
        // Nothing typed: the most used.
        assert_eq!(suggest_tags("", &tags, 3), ["rust", "rustfmt", "bug"]);
        // Prefix matches first, then merely-containing ones.
        assert_eq!(suggest_tags("rus", &tags, 8), ["rust", "rustfmt", "trust"]);
        // Case, '#' and spaces are folded like a tag.
        assert_eq!(suggest_tags("#BU", &tags, 8), ["bug"]);
        // Only the piece after the last comma counts, and tags already in
        // the box are not offered again.
        assert_eq!(suggest_tags("rust, ru", &tags, 8), ["rustfmt", "trust"]);
        assert!(suggest_tags("zzz", &tags, 8).is_empty());
        assert!(suggest_tags("x", &[], 8).is_empty());
    }

    #[test]
    fn choosing_a_suggestion_replaces_the_piece_being_typed() {
        assert_eq!(complete_tag("ru", "rust"), "rust, ");
        assert_eq!(complete_tag("bug, ru", "rust"), "bug, rust, ");
        assert_eq!(complete_tag("bug,  ", "perf"), "bug, perf, ");
        assert_eq!(complete_tag("a\nb", "c"), "a, c, ");
        assert_eq!(complete_tag("", "x"), "x, ");
    }
}
