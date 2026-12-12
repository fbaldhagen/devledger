//! Pure presentation logic for next actions (no widgets).

use std::collections::HashMap;

use devledger_application::ports::SearchTarget;
use devledger_domain::common::Timestamp;
use devledger_domain::kanban::TaskId;
use devledger_domain::next_actions::{ActionStatus, NextAction, NextActionInput};
use devledger_domain::projects::ProjectId;
use devledger_domain::repositories::RepositoryId;

use crate::board::{CardLink, LinkNames};
use crate::text::count;

/// The tallest the actions panel grows inside a journal entry or a decision
/// before it scrolls (it was 220; slice 29 doubled it).
pub const COMPACT_MAX_HEIGHT: i32 = 440;

/// The names behind an action's links. A name that could not be read is
/// simply missing (the link then shows a plain word).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names {
    pub projects: HashMap<ProjectId, String>,
    pub tasks: HashMap<TaskId, String>,
    pub links: LinkNames,
}

/// The links an action shows, in a fixed order: project, repository, note,
/// decision, task. Each says where it goes. (A task is opened through its
/// project, so a task link needs the action's project; the application
/// layer always fills it in.)
#[must_use]
pub fn action_links(action: &NextAction, names: &Names) -> Vec<CardLink> {
    let mut links = Vec::new();
    if let Some(id) = action.project {
        let label = names
            .projects
            .get(&id)
            .map_or_else(|| "Project".to_owned(), |name| format!("Project · {name}"));
        links.push(CardLink {
            label,
            target: SearchTarget::Project(id),
        });
    }
    if let Some(id) = action.repository {
        let label = names.links.repositories.get(&id).map_or_else(
            || "Repository".to_owned(),
            |name| format!("Repository · {name}"),
        );
        links.push(CardLink {
            label,
            target: SearchTarget::Repository(id),
        });
    }
    if let Some(id) = action.journal_entry {
        let label = names
            .links
            .entries
            .get(&id)
            .map_or_else(|| "Note".to_owned(), |title| format!("Note · {title}"));
        links.push(CardLink {
            label,
            target: SearchTarget::JournalEntry(id),
        });
    }
    if let Some(id) = action.decision {
        let label = names
            .links
            .decisions
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "Decision".to_owned());
        links.push(CardLink {
            label,
            target: SearchTarget::Decision(id),
        });
    }
    if let (Some(task), Some(project)) = (action.task, action.project) {
        let label = names
            .tasks
            .get(&task)
            .map_or_else(|| "Task".to_owned(), |title| format!("Task · {title}"));
        links.push(CardLink {
            label,
            target: SearchTarget::Task(project, task),
        });
    }
    links
}

/// What a row shows, precomputed so row building needs no state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionRow {
    pub title: String,
    /// Second line: first line of the description, then when it happened.
    pub detail: String,
    /// Third line: where the action points (repository, note, decision,
    /// task), or
    /// empty. The project is left out: a list is already about one place.
    pub links: String,
    pub done: bool,
}

/// A line without the Markdown that only shapes it: leading `#`, `>`, bullet
/// and number markers. (A description is Markdown; a list row shows it as
/// plain words.)
fn without_markers(line: &str) -> &str {
    let mut rest = line.trim_start_matches(['#', '>', ' ', '\t']);
    loop {
        let before = rest;
        for bullet in ["- ", "* ", "+ "] {
            if let Some(stripped) = rest.strip_prefix(bullet) {
                rest = stripped.trim_start();
            }
        }
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && digits <= 3 {
            if let Some(stripped) = rest[digits..].strip_prefix(". ") {
                rest = stripped.trim_start();
            }
        }
        if rest == before {
            return rest.trim();
        }
    }
}

/// The first line of a description, shortened for a list row.
pub(crate) fn first_line(text: &str) -> String {
    const LIMIT: usize = 90;
    let line = text.lines().map(without_markers).find(|l| !l.is_empty());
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
pub fn row(action: &NextAction, names: &Names, time: &dyn Fn(Timestamp) -> String) -> ActionRow {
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
    let links: Vec<String> = action_links(action, names)
        .into_iter()
        .filter(|link| !matches!(link.target, SearchTarget::Project(_)))
        .map(|link| link.label)
        .collect();
    ActionRow {
        title: action.title.to_string(),
        detail,
        links: links.join(" | "),
        done: action.status() == ActionStatus::Done,
    }
}

/// The lines under the title in the reader: whether it is done, and when it
/// was added and last changed (the change only when it differs).
#[must_use]
pub fn reader_lines(action: &NextAction, time: &dyn Fn(Timestamp) -> String) -> Vec<String> {
    let mut lines = Vec::new();
    lines.push(match action.completed_at {
        Some(done) => format!("Done {}", time(done)),
        None => "Open".to_owned(),
    });
    lines.push(format!("Added {}", time(action.created_at)));
    if action.updated_at != action.created_at {
        lines.push(format!("Changed {}", time(action.updated_at)));
    }
    lines
}

/// What the reader's description area shows: the text, or a quiet line when
/// there is none.
#[must_use]
pub fn description_or_hint(description: &str) -> (&str, bool) {
    if description.trim().is_empty() {
        ("No details yet. Use Edit to add some.", false)
    } else {
        (description, true)
    }
}

/// The word on the button that flips an action's state.
#[must_use]
pub fn toggle_label(status: ActionStatus) -> &'static str {
    match status {
        ActionStatus::Open => "Mark as Done",
        ActionStatus::Done => "Reopen",
    }
}

/// What the editor says about the repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepositoryEdit {
    /// The editor did not offer the choice: leave the link as it is.
    Keep,
    /// The editor offered it and this is the answer (`None` = no repository).
    Set(Option<RepositoryId>),
}

/// `base` with what the editor holds. The links the editor does not offer
/// (project, note, decision) and the status stay as they were; the
/// repository changes only when the editor offered the choice.
#[must_use]
pub fn apply_edit(
    base: &NextActionInput,
    title: &str,
    description: &str,
    repository: RepositoryEdit,
) -> NextActionInput {
    let mut input = base.clone();
    title.clone_into(&mut input.title);
    description.clone_into(&mut input.description);
    if let RepositoryEdit::Set(repository) = repository {
        input.repository = repository;
    }
    input
}

/// After a reload, the reader stays on `open` only while that action still
/// exists; otherwise the list shows again.
#[must_use]
pub fn reader_survives(
    open: Option<devledger_domain::next_actions::NextActionId>,
    actions: &[NextAction],
) -> bool {
    open.is_some_and(|id| actions.iter().any(|a| a.id == id))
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
        let r = row(
            &make("Ship", "", ActionStatus::Open),
            &Names::default(),
            &time,
        );
        assert_eq!(r.title, "Ship");
        assert_eq!(r.detail, "Added @5");
        assert!(!r.done);
    }

    #[test]
    fn a_done_row_says_when_it_was_finished() {
        let r = row(
            &make("Ship", "", ActionStatus::Done),
            &Names::default(),
            &time,
        );
        assert_eq!(r.detail, "Done @5");
        assert!(r.done);
    }

    #[test]
    fn the_description_contributes_only_its_first_line() {
        let r = row(
            &make("Ship", "\n  first line \nsecond", ActionStatus::Open),
            &Names::default(),
            &time,
        );
        assert_eq!(r.detail, "first line · Added @5");
    }

    #[test]
    fn a_long_first_line_is_shortened() {
        let r = row(
            &make("Ship", &"é".repeat(200), ActionStatus::Open),
            &Names::default(),
            &time,
        );
        assert!(r.detail.starts_with(&"é".repeat(90)));
        assert!(r.detail.contains("… · Added"), "{}", r.detail);
        let exact = row(
            &make("Ship", &"é".repeat(90), ActionStatus::Open),
            &Names::default(),
            &time,
        );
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

    fn linked(input: NextActionInput) -> NextAction {
        NextAction::create(
            &NextActionInput {
                title: "Link".to_owned(),
                ..input
            },
            at(5),
        )
        .unwrap()
    }

    #[test]
    fn the_first_line_shows_words_not_markdown_markers() {
        for (source, shown) in [
            ("## Plan", "Plan"),
            ("> quoted", "quoted"),
            ("- item", "item"),
            ("* item", "item"),
            ("12. step", "step"),
            ("- 1. nested", "nested"),
            ("\n\n  ### Deep heading  ", "Deep heading"),
            ("plain 2. text", "plain 2. text"),
            ("123. last short number", "last short number"),
            ("2026. a year, not a list", "2026. a year, not a list"),
            ("1.5 is a number", "1.5 is a number"),
            ("-dash without space", "-dash without space"),
        ] {
            assert_eq!(first_line(source), shown, "{source:?}");
        }
        assert_eq!(first_line("###"), "", "only markers means no line");
        assert_eq!(first_line("- \n## \nreal"), "real");
    }

    #[test]
    fn links_come_in_a_fixed_order_with_their_names() {
        let (project, repo, entry, adr) = (
            ProjectId::generate(),
            RepositoryId::generate(),
            devledger_domain::journal::JournalEntryId::generate(),
            devledger_domain::decisions::DecisionId::generate(),
        );
        let action = linked(NextActionInput {
            project: Some(project),
            repository: Some(repo),
            journal_entry: Some(entry),
            decision: Some(adr),
            ..NextActionInput::default()
        });
        let mut names = Names::default();
        names.projects.insert(project, "Ledger".to_owned());
        names.links.repositories.insert(repo, "api".to_owned());
        names.links.entries.insert(entry, "Why SQLite".to_owned());
        names
            .links
            .decisions
            .insert(adr, "ADR 3 · Use SQLite".to_owned());
        let links = action_links(&action, &names);
        let labels: Vec<_> = links.iter().map(|l| l.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Project · Ledger",
                "Repository · api",
                "Note · Why SQLite",
                "ADR 3 · Use SQLite"
            ]
        );
        assert_eq!(links[0].target, SearchTarget::Project(project));
        assert_eq!(links[1].target, SearchTarget::Repository(repo));
        assert_eq!(links[2].target, SearchTarget::JournalEntry(entry));
        assert_eq!(links[3].target, SearchTarget::Decision(adr));
    }

    #[test]
    fn a_task_link_comes_last_names_the_task_and_opens_it_through_its_project() {
        let (project, task) = (ProjectId::generate(), TaskId::generate());
        let action = linked(NextActionInput {
            project: Some(project),
            decision: Some(devledger_domain::decisions::DecisionId::generate()),
            task: Some(task),
            ..NextActionInput::default()
        });
        let mut names = Names::default();
        names.tasks.insert(task, "Ship it".to_owned());
        let links = action_links(&action, &names);
        let last = links.last().unwrap();
        assert_eq!(last.label, "Task · Ship it");
        assert_eq!(last.target, SearchTarget::Task(project, task));
        assert_eq!(links.len(), 3, "project, decision, task");

        // An unread name still shows, with a plain word.
        let unnamed = action_links(&action, &Names::default());
        assert_eq!(unnamed.last().unwrap().label, "Task");
    }

    #[test]
    fn a_task_link_without_a_project_is_left_out_rather_than_guessed() {
        // The application layer always fills the project in; a row that
        // somehow lacks it must not invent where the task is.
        let action = linked(NextActionInput {
            task: Some(TaskId::generate()),
            ..NextActionInput::default()
        });
        assert!(action_links(&action, &Names::default()).is_empty());
    }

    #[test]
    fn a_list_row_names_the_task_but_not_the_project() {
        let (project, task) = (ProjectId::generate(), TaskId::generate());
        let action = linked(NextActionInput {
            project: Some(project),
            task: Some(task),
            ..NextActionInput::default()
        });
        let mut names = Names::default();
        names.projects.insert(project, "Ledger".to_owned());
        names.tasks.insert(task, "Ship it".to_owned());
        assert_eq!(
            row(&action, &names, &|t| format!("@{}", t.unix_millis())).links,
            "Task · Ship it"
        );
    }

    #[test]
    fn editing_an_action_keeps_its_task() {
        let task = TaskId::generate();
        let base = NextActionInput {
            task: Some(task),
            ..NextActionInput::default()
        };
        let edited = apply_edit(&base, "New title", "New text", RepositoryEdit::Keep);
        assert_eq!(edited.task, Some(task));
        let with_repo = apply_edit(&base, "T", "", RepositoryEdit::Set(None));
        assert_eq!(with_repo.task, Some(task));
    }

    #[test]
    fn a_link_whose_name_is_unknown_still_shows_with_a_plain_word() {
        let action = linked(NextActionInput {
            project: Some(ProjectId::generate()),
            repository: Some(RepositoryId::generate()),
            journal_entry: Some(devledger_domain::journal::JournalEntryId::generate()),
            decision: Some(devledger_domain::decisions::DecisionId::generate()),
            ..NextActionInput::default()
        });
        let links = action_links(&action, &Names::default());
        let labels: Vec<_> = links.iter().map(|l| l.label.as_str()).collect();
        assert_eq!(labels, ["Project", "Repository", "Note", "Decision"]);
        assert!(action_links(&linked(NextActionInput::default()), &Names::default()).is_empty());
    }

    #[test]
    fn a_row_names_its_links_but_not_its_project() {
        let (project, repo) = (ProjectId::generate(), RepositoryId::generate());
        let action = linked(NextActionInput {
            project: Some(project),
            repository: Some(repo),
            ..NextActionInput::default()
        });
        let mut names = Names::default();
        names.projects.insert(project, "Ledger".to_owned());
        names.links.repositories.insert(repo, "api".to_owned());
        let r = row(&action, &names, &time);
        assert_eq!(r.links, "Repository · api");
        let only_project = linked(NextActionInput {
            project: Some(project),
            ..NextActionInput::default()
        });
        assert_eq!(row(&only_project, &names, &time).links, "");
    }

    #[test]
    fn the_reader_says_what_state_it_is_in_and_when() {
        let open = make("a", "", ActionStatus::Open);
        assert_eq!(reader_lines(&open, &time), ["Open", "Added @5"]);
        let done = make("a", "", ActionStatus::Done);
        assert_eq!(reader_lines(&done, &time)[0], "Done @5");
        let mut changed = make("a", "", ActionStatus::Open);
        changed.updated_at = at(9);
        assert_eq!(
            reader_lines(&changed, &time),
            ["Open", "Added @5", "Changed @9"]
        );
    }

    #[test]
    fn no_details_shows_a_hint_and_real_details_show_themselves() {
        assert_eq!(
            description_or_hint("  \n "),
            ("No details yet. Use Edit to add some.", false)
        );
        assert_eq!(description_or_hint("## Do it"), ("## Do it", true));
    }

    #[test]
    fn the_toggle_says_what_it_will_do() {
        assert_eq!(toggle_label(ActionStatus::Open), "Mark as Done");
        assert_eq!(toggle_label(ActionStatus::Done), "Reopen");
    }

    #[test]
    fn an_edit_changes_text_and_only_changes_the_repository_when_offered() {
        let (project, repo, other) = (
            ProjectId::generate(),
            RepositoryId::generate(),
            RepositoryId::generate(),
        );
        let base = NextActionInput {
            title: "old".to_owned(),
            description: "old text".to_owned(),
            project: Some(project),
            repository: Some(repo),
            status: ActionStatus::Done,
            ..NextActionInput::default()
        };
        let not_offered = apply_edit(&base, "new", "new text", RepositoryEdit::Keep);
        assert_eq!(not_offered.title, "new");
        assert_eq!(not_offered.description, "new text");
        assert_eq!(not_offered.repository, Some(repo), "kept when not offered");
        assert_eq!(not_offered.project, Some(project));
        assert_eq!(not_offered.status, ActionStatus::Done);
        assert_eq!(
            apply_edit(&base, "t", "", RepositoryEdit::Set(Some(other))).repository,
            Some(other)
        );
        assert_eq!(
            apply_edit(&base, "t", "", RepositoryEdit::Set(None)).repository,
            None,
            "choosing no repository clears it"
        );
    }

    #[test]
    fn the_reader_stays_only_while_its_action_exists() {
        let a = make("a", "", ActionStatus::Open);
        let b = make("b", "", ActionStatus::Open);
        assert!(reader_survives(Some(a.id), &[a.clone(), b.clone()]));
        assert!(!reader_survives(Some(a.id), &[b]));
        assert!(!reader_survives(None, &[a]));
    }
}
