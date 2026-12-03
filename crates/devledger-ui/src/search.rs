//! Pure presentation logic for search results (no widgets).

use std::collections::HashMap;

use devledger_application::ports::{SearchHit, SearchKind};
use devledger_domain::projects::ProjectId;

/// The heading a kind of result is listed under.
#[must_use]
pub const fn kind_title(kind: SearchKind) -> &'static str {
    match kind {
        SearchKind::Project => "Projects",
        SearchKind::Repository => "Repositories",
        SearchKind::JournalEntry => "Journal",
        SearchKind::Decision => "Decisions",
        SearchKind::NextAction => "Next actions",
    }
}

/// The second line of a result: its qualifier, its project, and where the
/// words were found, in that order, or why it cannot be opened.
#[must_use]
pub fn subtitle(hit: &SearchHit, project_names: &HashMap<ProjectId, String>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(label) = &hit.label {
        parts.push(label.clone());
    }
    if let Some(name) = hit.project.and_then(|id| project_names.get(&id)) {
        parts.push(format!("in {name}"));
    }
    if !hit.snippet.is_empty() {
        parts.push(hit.snippet.clone());
    }
    if hit.open.is_none() {
        parts.push("Not linked to anything, so there is nowhere to open it".to_owned());
    }
    parts.join(" · ")
}

/// What the palette says when it has no results to list.
#[must_use]
pub fn empty_text(typed: &str, searched: bool) -> String {
    if typed.trim().is_empty() {
        "Type to search projects, repositories, notes, decisions and next actions.".to_owned()
    } else if searched {
        format!("Nothing matches “{}”.", typed.trim())
    } else {
        String::new()
    }
}

/// The index of the next result that can be opened, moving `step` places
/// from `current` (`None` = nothing selected) and not wrapping. Results with
/// nowhere to go are skipped.
#[must_use]
pub fn next_openable(hits: &[SearchHit], current: Option<usize>, step: isize) -> Option<usize> {
    let mut index = match current {
        Some(i) => isize::try_from(i).ok()?.checked_add(step)?,
        None if step > 0 => 0,
        None => isize::try_from(hits.len()).ok()? - 1,
    };
    while let Ok(i) = usize::try_from(index) {
        match hits.get(i) {
            None => return None,
            Some(hit) if hit.open.is_some() => return Some(i),
            Some(_) => index += step.signum(),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use devledger_application::ports::SearchTarget;
    use devledger_domain::projects::ProjectId;

    use super::*;

    fn hit(open: bool) -> SearchHit {
        SearchHit {
            kind: SearchKind::JournalEntry,
            open: open.then(|| SearchTarget::Project(ProjectId::generate())),
            title: "T".to_owned(),
            label: None,
            snippet: String::new(),
            project: None,
        }
    }

    #[test]
    fn every_kind_has_its_own_heading() {
        let titles: std::collections::HashSet<_> =
            SearchKind::ALL.iter().map(|k| kind_title(*k)).collect();
        assert_eq!(titles.len(), SearchKind::ALL.len());
    }

    #[test]
    fn the_subtitle_orders_label_project_and_snippet() {
        let project = ProjectId::generate();
        let names = HashMap::from([(project, "Apollo".to_owned())]);
        let mut h = hit(true);
        h.label = Some("ADR 3".to_owned());
        h.project = Some(project);
        h.snippet = "…the engine…".to_owned();
        assert_eq!(subtitle(&h, &names), "ADR 3 · in Apollo · …the engine…");
    }

    #[test]
    fn missing_parts_are_left_out_and_unknown_projects_are_not_named() {
        let mut h = hit(true);
        assert_eq!(subtitle(&h, &HashMap::new()), "");
        h.project = Some(ProjectId::generate());
        assert_eq!(subtitle(&h, &HashMap::new()), "");
        h.snippet = "x".to_owned();
        assert_eq!(subtitle(&h, &HashMap::new()), "x");
    }

    #[test]
    fn a_result_that_cannot_be_opened_says_so() {
        assert!(subtitle(&hit(false), &HashMap::new()).contains("Not linked to anything"));
    }

    #[test]
    fn empty_wording_depends_on_what_was_typed() {
        assert!(empty_text("  ", true).starts_with("Type to search"));
        assert_eq!(empty_text(" zebra ", true), "Nothing matches “zebra”.");
        assert_eq!(empty_text("zebra", false), "");
    }

    #[test]
    fn moving_skips_unopenable_results_and_stops_at_the_ends() {
        let hits = [hit(false), hit(true), hit(false), hit(true), hit(false)];
        assert_eq!(next_openable(&hits, None, 1), Some(1));
        assert_eq!(next_openable(&hits, Some(1), 1), Some(3));
        assert_eq!(next_openable(&hits, Some(3), 1), None);
        assert_eq!(next_openable(&hits, None, -1), Some(3));
        assert_eq!(next_openable(&hits, Some(3), -1), Some(1));
        assert_eq!(next_openable(&hits, Some(1), -1), None);
        let all_openable = [hit(true), hit(true), hit(true)];
        assert_eq!(next_openable(&all_openable, None, 1), Some(0));
        assert_eq!(next_openable(&all_openable, None, -1), Some(2));
        assert_eq!(next_openable(&all_openable, Some(0), -1), None);
        assert_eq!(next_openable(&all_openable, Some(2), 1), None);
        assert_eq!(next_openable(&[], None, 1), None);
        assert_eq!(next_openable(&[hit(false)], None, 1), None);
    }
}
