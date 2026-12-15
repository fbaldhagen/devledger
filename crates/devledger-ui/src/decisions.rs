//! What the decisions list shows and which links the editor offers (pure
//! logic).
//!
//! Nothing here touches GTK. Times are formatted by a function the caller
//! passes in.

use devledger_domain::common::Timestamp;
use devledger_domain::decisions::{Decision, DecisionId, DecisionStatus, TextField};
use devledger_domain::journal::JournalEntryId;
use devledger_domain::projects::ProjectId;

/// What the person asked to see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Filter {
    pub project: Option<ProjectId>,
    pub status: Option<DecisionStatus>,
}

impl Filter {
    #[must_use]
    pub fn matches(&self, decision: &Decision) -> bool {
        self.project.is_none_or(|wanted| decision.project == wanted)
            && self.status.is_none_or(|wanted| decision.status == wanted)
    }
}

#[must_use]
pub const fn status_label(status: DecisionStatus) -> &'static str {
    match status {
        DecisionStatus::Proposed => "Proposed",
        DecisionStatus::Accepted => "Accepted",
        DecisionStatus::Superseded => "Superseded",
        DecisionStatus::Deprecated => "Deprecated",
    }
}

/// The heading of one of the five texts.
#[must_use]
pub const fn section_label(field: TextField) -> &'static str {
    match field {
        TextField::Context => "Context",
        TextField::Decision => "Decision",
        TextField::Rationale => "Rationale",
        TextField::Alternatives => "Alternatives considered",
        TextField::Consequences => "Consequences and trade-offs",
    }
}

/// "ADR 7 · Use SQLite". Numbers only mean something within a project, which
/// is why the list's second line names the project.
#[must_use]
pub fn row_title(decision: &Decision) -> String {
    format!("ADR {} · {}", decision.number, decision.title)
}

/// The second line of a list row: project, status and when it last changed.
#[must_use]
pub fn row_subtitle(
    decision: &Decision,
    project: &str,
    time: &dyn Fn(Timestamp) -> String,
) -> String {
    format!(
        "{project} · {} · {}",
        status_label(decision.status),
        time(decision.updated_at)
    )
}

/// A decision that is no longer in force is shown dimmed.
#[must_use]
pub fn is_dimmed(decision: &Decision) -> bool {
    matches!(
        decision.status,
        DecisionStatus::Superseded | DecisionStatus::Deprecated
    )
}

/// The lower-case text the list's search box matches: the number as written
/// in the list, the project, the status and all five texts.
#[must_use]
pub fn search_text(decision: &Decision, project: &str) -> String {
    let mut text = format!(
        "adr {} {} {project} {}",
        decision.number,
        decision.title,
        status_label(decision.status)
    );
    for field in TextField::ALL {
        text.push(' ');
        text.push_str(decision.text(field));
    }
    text.to_lowercase()
}

/// Names of what a decision is linked to, for its detail pane. They are passed
/// in because the things they name may no longer exist.
#[derive(Debug, Clone, Copy, Default)]
pub struct LinkNames<'a> {
    pub project: &'a str,
    pub repository: Option<&'a str>,
    /// "ADR 4 · Title" of the decision that replaced this one.
    pub replacement: Option<&'a str>,
}

/// Facts about a decision for its detail pane.
#[must_use]
pub fn meta_lines(
    decision: &Decision,
    names: LinkNames<'_>,
    time: &dyn Fn(Timestamp) -> String,
) -> Vec<String> {
    let mut lines = vec![
        format!("Status: {}", status_label(decision.status)),
        format!("Project: {}", names.project),
    ];
    if let Some(name) = names.repository {
        lines.push(format!("Repository: {name}"));
    }
    if let Some(name) = names.replacement {
        lines.push(format!("Replaced by {name}"));
    } else if decision.status == DecisionStatus::Superseded {
        lines.push("Replacement not recorded".to_owned());
    }
    lines.push(format!("Created {}", time(decision.created_at)));
    if decision.updated_at != decision.created_at {
        lines.push(format!("Last changed {}", time(decision.updated_at)));
    }
    lines
}

/// Decisions another decision of `project` can be replaced by: same project,
/// never the decision itself, in number order.
#[must_use]
pub fn replacement_candidates(
    all: &[Decision],
    project: ProjectId,
    this: Option<DecisionId>,
) -> Vec<(DecisionId, String)> {
    let mut candidates: Vec<&Decision> = all
        .iter()
        .filter(|d| d.project == project && Some(d.id) != this)
        .collect();
    candidates.sort_by_key(|d| d.number);
    candidates
        .into_iter()
        .map(|d| (d.id, row_title(d)))
        .collect()
}

/// Journal entries not yet linked, in the order given.
#[must_use]
pub fn unlinked_entries(
    entries: &[(JournalEntryId, String)],
    linked: &[JournalEntryId],
) -> Vec<(JournalEntryId, String)> {
    entries
        .iter()
        .filter(|(id, _)| !linked.contains(id))
        .cloned()
        .collect()
}

/// The title of a linked entry, or a note that it has gone.
#[must_use]
pub fn entry_title(entries: &[(JournalEntryId, String)], id: JournalEntryId) -> String {
    entries
        .iter()
        .find(|(entry, _)| *entry == id)
        .map_or_else(|| "(no longer available)".to_owned(), |(_, t)| t.clone())
}

/// Which project a new decision's editor starts on, as an index into
/// `projects` (a decision always has one, so there is no "none"): the one that
/// was asked for (a button on that project's page), else the one the list is
/// filtered to, else the first.
#[must_use]
pub fn starting_project(
    projects: &[(ProjectId, String)],
    asked_for: Option<ProjectId>,
    filtered_to: Option<ProjectId>,
) -> usize {
    [asked_for, filtered_to]
        .into_iter()
        .flatten()
        .find_map(|wanted| projects.iter().position(|(id, _)| *id == wanted))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use devledger_domain::decisions::{DecisionInput, DecisionNumber};

    use super::*;

    fn named(names: &[&str]) -> Vec<(ProjectId, String)> {
        names
            .iter()
            .map(|n| (ProjectId::generate(), (*n).to_owned()))
            .collect()
    }

    #[test]
    fn a_new_decision_starts_on_the_project_asked_for() {
        let projects = named(&["A", "B", "C"]);
        let (b, c) = (projects[1].0, projects[2].0);
        assert_eq!(starting_project(&projects, Some(b), None), 1);
        // The ask wins over the list's filter.
        assert_eq!(starting_project(&projects, Some(b), Some(c)), 1);
    }

    #[test]
    fn without_an_ask_the_filter_decides_and_then_the_first_project() {
        let projects = named(&["A", "B", "C"]);
        assert_eq!(starting_project(&projects, None, Some(projects[2].0)), 2);
        assert_eq!(starting_project(&projects, None, None), 0);
    }

    #[test]
    fn a_project_that_is_not_in_the_list_does_not_hide_the_next_choice() {
        let projects = named(&["A", "B"]);
        let gone = ProjectId::generate();
        assert_eq!(
            starting_project(&projects, Some(gone), Some(projects[1].0)),
            1
        );
        assert_eq!(starting_project(&projects, Some(gone), None), 0);
        assert_eq!(starting_project(&[], Some(gone), None), 0);
    }

    fn time(value: Timestamp) -> String {
        format!("t{}", value.unix_millis())
    }

    fn decision(project: ProjectId, number: u32, title: &str, status: DecisionStatus) -> Decision {
        Decision::create(
            &DecisionInput {
                title: title.to_owned(),
                context: "We need PERSISTENCE".to_owned(),
                alternatives: "Postgres".to_owned(),
                status,
                project: Some(project),
                ..DecisionInput::default()
            },
            DecisionNumber::new(number).unwrap(),
            Timestamp::from_unix_millis(10),
        )
        .unwrap()
    }

    #[test]
    fn the_filter_combines_project_and_status() {
        let (apollo, gemini) = (ProjectId::generate(), ProjectId::generate());
        let accepted = decision(apollo, 1, "A", DecisionStatus::Accepted);
        let proposed = decision(gemini, 1, "B", DecisionStatus::Proposed);

        let any = Filter::default();
        assert!(any.matches(&accepted) && any.matches(&proposed));

        let by_project = Filter {
            project: Some(apollo),
            ..Filter::default()
        };
        assert!(by_project.matches(&accepted) && !by_project.matches(&proposed));

        let by_status = Filter {
            status: Some(DecisionStatus::Proposed),
            ..Filter::default()
        };
        assert!(!by_status.matches(&accepted) && by_status.matches(&proposed));

        let both = Filter {
            project: Some(apollo),
            status: Some(DecisionStatus::Proposed),
        };
        assert!(!both.matches(&accepted) && !both.matches(&proposed));
    }

    #[test]
    fn rows_show_the_number_the_project_the_status_and_the_time() {
        let apollo = ProjectId::generate();
        let d = decision(apollo, 7, "Use SQLite", DecisionStatus::Accepted);
        assert_eq!(row_title(&d), "ADR 7 · Use SQLite");
        assert_eq!(row_subtitle(&d, "Apollo", &time), "Apollo · Accepted · t10");
    }

    #[test]
    fn only_decisions_no_longer_in_force_are_dimmed() {
        let apollo = ProjectId::generate();
        for (status, dimmed) in [
            (DecisionStatus::Proposed, false),
            (DecisionStatus::Accepted, false),
            (DecisionStatus::Superseded, true),
            (DecisionStatus::Deprecated, true),
        ] {
            assert_eq!(is_dimmed(&decision(apollo, 1, "x", status)), dimmed);
        }
    }

    #[test]
    fn search_covers_number_title_project_status_and_every_text() {
        let d = decision(
            ProjectId::generate(),
            12,
            "Use SQLite",
            DecisionStatus::Accepted,
        );
        let text = search_text(&d, "Apollo");
        for wanted in [
            "adr 12",
            "use sqlite",
            "apollo",
            "accepted",
            "persistence",
            "postgres",
        ] {
            assert!(text.contains(wanted), "{wanted} in {text}");
        }
        assert_eq!(text, text.to_lowercase());
    }

    #[test]
    fn meta_lines_say_what_is_linked_and_what_is_missing() {
        let apollo = ProjectId::generate();
        let mut d = decision(apollo, 1, "x", DecisionStatus::Superseded);
        let names = LinkNames {
            project: "Apollo",
            ..LinkNames::default()
        };
        let lines = meta_lines(&d, names, &time);
        assert_eq!(
            lines,
            [
                "Status: Superseded",
                "Project: Apollo",
                "Replacement not recorded",
                "Created t10"
            ]
        );

        d.updated_at = Timestamp::from_unix_millis(99);
        let names = LinkNames {
            project: "Apollo",
            repository: Some("moon"),
            replacement: Some("ADR 2 · Newer"),
        };
        let lines = meta_lines(&d, names, &time);
        assert!(lines.contains(&"Repository: moon".to_owned()));
        assert!(lines.contains(&"Replaced by ADR 2 · Newer".to_owned()));
        assert!(lines.contains(&"Last changed t99".to_owned()));
        assert!(!lines.contains(&"Replacement not recorded".to_owned()));

        // An accepted decision never claims a missing replacement.
        let accepted = decision(apollo, 1, "x", DecisionStatus::Accepted);
        let lines = meta_lines(&accepted, LinkNames::default(), &time);
        assert!(!lines.iter().any(|l| l.contains("eplace")), "{lines:?}");
    }

    #[test]
    fn replacement_candidates_are_the_same_projects_other_decisions_in_number_order() {
        let (apollo, gemini) = (ProjectId::generate(), ProjectId::generate());
        let three = decision(apollo, 3, "Three", DecisionStatus::Accepted);
        let one = decision(apollo, 1, "One", DecisionStatus::Accepted);
        let two = decision(apollo, 2, "Two", DecisionStatus::Accepted);
        let foreign = decision(gemini, 1, "Foreign", DecisionStatus::Accepted);
        let all = [three.clone(), foreign, one.clone(), two.clone()];

        let names: Vec<String> = replacement_candidates(&all, apollo, Some(two.id))
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        assert_eq!(names, ["ADR 1 · One", "ADR 3 · Three"]);

        let for_new: Vec<DecisionId> = replacement_candidates(&all, apollo, None)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(for_new, [one.id, two.id, three.id]);
    }

    #[test]
    fn entries_already_linked_are_not_offered_again() {
        let (a, b, c) = (
            JournalEntryId::generate(),
            JournalEntryId::generate(),
            JournalEntryId::generate(),
        );
        let entries = vec![
            (a, "A".to_owned()),
            (b, "B".to_owned()),
            (c, "C".to_owned()),
        ];
        let offered = unlinked_entries(&entries, &[b]);
        assert_eq!(
            offered.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(),
            ["A", "C"]
        );
        assert_eq!(unlinked_entries(&entries, &[]).len(), 3);

        assert_eq!(entry_title(&entries, b), "B");
        assert_eq!(
            entry_title(&entries, JournalEntryId::generate()),
            "(no longer available)"
        );
    }

    #[test]
    fn every_text_has_its_own_heading() {
        let labels: std::collections::HashSet<_> =
            TextField::ALL.into_iter().map(section_label).collect();
        assert_eq!(labels.len(), 5);
        for status in DecisionStatus::ALL {
            assert!(!status_label(status).is_empty());
        }
    }
}
