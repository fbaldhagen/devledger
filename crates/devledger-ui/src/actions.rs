//! Pure presentation logic for next actions (no widgets).

use devledger_domain::common::Timestamp;
use devledger_domain::next_actions::{ActionStatus, NextAction};
use devledger_domain::repositories::RepositoryId;

use crate::text::count;

/// What a row shows, precomputed so row building needs no state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionRow {
    pub title: String,
    /// Second line: first line of the description, then when it happened.
    pub detail: String,
    pub done: bool,
}

/// The first line of a description, shortened for a list row.
pub(crate) fn first_line(text: &str) -> String {
    const LIMIT: usize = 90;
    let line = text.lines().map(str::trim).find(|l| !l.is_empty());
    match line {
        None => String::new(),
        Some(line) if line.chars().count() <= LIMIT => line.to_owned(),
        Some(line) => {
            let cut: String = line.chars().take(LIMIT).collect();
            format!("{}…", cut.trim_end())
        }
    }
}

#[must_use]
pub fn row(action: &NextAction, time: &dyn Fn(Timestamp) -> String) -> ActionRow {
    let when = match action.completed_at {
        Some(done) => format!("Done {}", time(done)),
        None => format!("Added {}", time(action.created_at)),
    };
    let described = first_line(&action.description);
    let detail = if described.is_empty() {
        when
    } else {
        format!("{described} · {when}")
    };
    ActionRow {
        title: action.title.to_string(),
        detail,
        done: action.status() == ActionStatus::Done,
    }
}

/// Which actions to show: everything, or only what is still open.
#[must_use]
pub fn visible(actions: &[NextAction], show_completed: bool) -> Vec<&NextAction> {
    actions
        .iter()
        .filter(|a| show_completed || a.status() == ActionStatus::Open)
        .collect()
}

/// "2 open · 3 done" for the panel header.
#[must_use]
pub fn summary(actions: &[NextAction]) -> String {
    let done = actions
        .iter()
        .filter(|a| a.status() == ActionStatus::Done)
        .count();
    let open = actions.len() - done;
    let open = u32::try_from(open).unwrap_or(u32::MAX);
    let done = u32::try_from(done).unwrap_or(u32::MAX);
    match (open, done) {
        (0, 0) => String::new(),
        (open, 0) => format!("{open} open"),
        (open, done) => format!("{open} open · {done} done"),
    }
}

/// The text shown when the list is empty.
#[must_use]
pub fn empty_text(any_completed_hidden: bool) -> &'static str {
    if any_completed_hidden {
        "Nothing left to do. Completed actions are hidden."
    } else {
        "No next actions yet."
    }
}

/// How many actions the toggle would reveal, for its tooltip.
#[must_use]
pub fn completed_label(actions: &[NextAction]) -> String {
    let done = actions
        .iter()
        .filter(|a| a.status() == ActionStatus::Done)
        .count();
    let done = u32::try_from(done).unwrap_or(u32::MAX);
    format!("Show {}", count(done, "completed action"))
}

/// What the repository drop-down in the action form offers: "No repository"
/// first, then the project's repositories in their order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryChoices {
    options: Vec<(String, Option<RepositoryId>)>,
    selected: usize,
}

impl RepositoryChoices {
    /// The labels, in the order the drop-down shows them.
    #[must_use]
    pub fn labels(&self) -> Vec<String> {
        self.options
            .iter()
            .map(|(label, _)| label.clone())
            .collect()
    }

    /// Which label starts selected.
    #[must_use]
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// The repository behind the index a form submitted as text. Anything
    /// that is not a valid index means no repository: nothing is guessed.
    #[must_use]
    pub fn chosen(&self, submitted: &str) -> Option<RepositoryId> {
        let index: usize = submitted.trim().parse().ok()?;
        self.options.get(index).and_then(|(_, id)| *id)
    }
}

/// Builds the choices from the project's `repositories`. A repository the
/// action already names stays selectable even when the project does not
/// list it (`current` carries its name), so saving never silently drops it.
#[must_use]
pub fn repository_choices(
    repositories: &[(RepositoryId, String)],
    current: Option<(RepositoryId, String)>,
) -> RepositoryChoices {
    let mut options: Vec<(String, Option<RepositoryId>)> = vec![("No repository".to_owned(), None)];
    options.extend(
        repositories
            .iter()
            .map(|(id, name)| (name.clone(), Some(*id))),
    );
    let mut selected = 0;
    if let Some((id, name)) = current {
        selected = if let Some(index) = options.iter().position(|(_, option)| *option == Some(id)) {
            index
        } else {
            options.push((format!("{name} (not in this project)"), Some(id)));
            options.len() - 1
        };
    }
    RepositoryChoices { options, selected }
}

#[cfg(test)]
mod tests {
    use devledger_domain::next_actions::NextActionInput;

    use super::*;

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_unix_millis(ms)
    }

    fn time(t: Timestamp) -> String {
        format!("@{}", t.unix_millis())
    }

    fn make(title: &str, description: &str, status: ActionStatus) -> NextAction {
        NextAction::create(
            &NextActionInput {
                title: title.to_owned(),
                description: description.to_owned(),
                status,
                ..NextActionInput::default()
            },
            at(5),
        )
        .unwrap()
    }

    #[test]
    fn an_open_row_says_when_it_was_added() {
        let r = row(&make("Ship", "", ActionStatus::Open), &time);
        assert_eq!(r.title, "Ship");
        assert_eq!(r.detail, "Added @5");
        assert!(!r.done);
    }

    #[test]
    fn a_done_row_says_when_it_was_finished() {
        let r = row(&make("Ship", "", ActionStatus::Done), &time);
        assert_eq!(r.detail, "Done @5");
        assert!(r.done);
    }

    #[test]
    fn the_description_contributes_only_its_first_line() {
        let r = row(
            &make("Ship", "\n  first line \nsecond", ActionStatus::Open),
            &time,
        );
        assert_eq!(r.detail, "first line · Added @5");
    }

    #[test]
    fn a_long_first_line_is_shortened() {
        let r = row(&make("Ship", &"é".repeat(200), ActionStatus::Open), &time);
        assert!(r.detail.starts_with(&"é".repeat(90)));
        assert!(r.detail.contains("… · Added"), "{}", r.detail);
        let exact = row(&make("Ship", &"é".repeat(90), ActionStatus::Open), &time);
        assert!(!exact.detail.contains('…'));
    }

    #[test]
    fn completed_actions_are_hidden_unless_asked_for() {
        let list = [
            make("a", "", ActionStatus::Open),
            make("b", "", ActionStatus::Done),
            make("c", "", ActionStatus::Open),
        ];
        let names = |show| -> Vec<String> {
            visible(&list, show)
                .iter()
                .map(|a| a.title.to_string())
                .collect()
        };
        assert_eq!(names(false), ["a", "c"]);
        assert_eq!(names(true), ["a", "b", "c"]);
    }

    #[test]
    fn the_summary_counts_open_and_done() {
        let o = || make("o", "", ActionStatus::Open);
        let d = || make("d", "", ActionStatus::Done);
        assert_eq!(summary(&[]), "");
        assert_eq!(summary(&[o(), o()]), "2 open");
        assert_eq!(summary(&[d()]), "0 open · 1 done");
        assert_eq!(summary(&[o(), d(), d()]), "1 open · 2 done");
    }

    #[test]
    fn empty_wording_depends_on_whether_something_is_hidden() {
        assert!(empty_text(true).contains("hidden"));
        assert!(!empty_text(false).contains("hidden"));
    }

    #[test]
    fn the_toggle_label_counts_what_it_would_show() {
        assert_eq!(
            completed_label(&[make("d", "", ActionStatus::Done)]),
            "Show 1 completed action"
        );
        assert_eq!(completed_label(&[]), "Show 0 completed actions");
    }

    fn repo(name: &str) -> (RepositoryId, String) {
        (RepositoryId::generate(), name.to_owned())
    }

    #[test]
    fn the_picker_offers_no_repository_first_then_the_projects_in_order() {
        let (api, web) = (repo("api"), repo("web"));
        let choices = repository_choices(&[api.clone(), web.clone()], None);
        assert_eq!(choices.labels(), ["No repository", "api", "web"]);
        assert_eq!(choices.selected(), 0);
        assert_eq!(choices.chosen("0"), None);
        assert_eq!(choices.chosen("1"), Some(api.0));
        assert_eq!(choices.chosen("2"), Some(web.0));
    }

    #[test]
    fn a_repository_the_action_already_names_starts_selected() {
        let (api, web) = (repo("api"), repo("web"));
        let choices = repository_choices(&[api.clone(), web.clone()], Some(web.clone()));
        assert_eq!(choices.selected(), 2);
        assert_eq!(choices.labels().len(), 3, "not added twice");
        assert_eq!(choices.chosen("2"), Some(web.0));
    }

    #[test]
    fn a_named_repository_outside_the_project_is_kept_and_says_so() {
        let (api, stray) = (repo("api"), repo("stray"));
        let choices = repository_choices(std::slice::from_ref(&api), Some(stray.clone()));
        assert_eq!(
            choices.labels(),
            ["No repository", "api", "stray (not in this project)"]
        );
        assert_eq!(choices.selected(), 2);
        assert_eq!(choices.chosen("2"), Some(stray.0));
        assert_eq!(choices.chosen("1"), Some(api.0));
    }

    #[test]
    fn a_project_without_repositories_still_offers_only_no_repository() {
        let choices = repository_choices(&[], None);
        assert_eq!(choices.labels(), ["No repository"]);
        assert_eq!(choices.chosen("0"), None);
    }

    #[test]
    fn a_submitted_index_that_makes_no_sense_means_no_repository() {
        let api = repo("api");
        let choices = repository_choices(std::slice::from_ref(&api), Some(api.clone()));
        for text in ["", "x", "-1", "9", "1.5", "4294967296999"] {
            assert_eq!(choices.chosen(text), None, "{text:?}");
        }
        assert!(
            choices.chosen(" 1 ").is_some(),
            "surrounding spaces are fine"
        );
    }
}
