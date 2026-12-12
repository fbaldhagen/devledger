//! Pure presentation logic for Kanban boards (no widgets).

use std::collections::HashMap;

use devledger_application::kanban::Board;
use devledger_application::ports::SearchTarget;
use devledger_domain::common::Timestamp;
use devledger_domain::decisions::{Decision, DecisionId};
use devledger_domain::journal::{JournalEntry, JournalEntryId};
use devledger_domain::kanban::{Column, ColumnId, Task, TaskId, TaskInput};
use devledger_domain::projects::ProjectId;
use devledger_domain::repositories::RepositoryId;

use crate::actions::first_line;
use crate::components::FieldSpec;

/// The most journal entries a task form offers, newest first.
pub const MAX_ENTRY_CHOICES: usize = 50;

/// The names behind the links on a board's cards.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkNames {
    pub repositories: HashMap<RepositoryId, String>,
    pub entries: HashMap<JournalEntryId, String>,
    /// Already worded ("ADR 3 · Title").
    pub decisions: HashMap<DecisionId, String>,
}

/// A link shown on a card: its words, and where it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardLink {
    pub label: String,
    pub target: SearchTarget,
}

/// "ADR 3 · Use SQLite".
#[must_use]
pub fn decision_label(decision: &Decision) -> String {
    format!("ADR {} · {}", decision.number, decision.title)
}

/// The links a card shows, in a fixed order: repository, note, decision. A
/// link whose name could not be read still shows, with a plain word.
#[must_use]
pub fn card_links(task: &Task, names: &LinkNames) -> Vec<CardLink> {
    let mut links = Vec::new();
    if let Some(id) = task.repository {
        let name = names
            .repositories
            .get(&id)
            .map_or("Repository", String::as_str);
        let label = if name == "Repository" {
            "Repository".to_owned()
        } else {
            format!("Repository · {name}")
        };
        links.push(CardLink {
            label,
            target: SearchTarget::Repository(id),
        });
    }
    if let Some(id) = task.journal_entry {
        let label = names
            .entries
            .get(&id)
            .map_or_else(|| "Note".to_owned(), |title| format!("Note · {title}"));
        links.push(CardLink {
            label,
            target: SearchTarget::JournalEntry(id),
        });
    }
    if let Some(id) = task.decision {
        let label = names
            .decisions
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "Decision".to_owned());
        links.push(CardLink {
            label,
            target: SearchTarget::Decision(id),
        });
    }
    links
}

/// "No tasks", "1 task", "3 tasks".
#[must_use]
pub fn task_count(count: usize) -> String {
    match count {
        0 => "No tasks".to_owned(),
        1 => "1 task".to_owned(),
        n => format!("{n} tasks"),
    }
}

/// "3 columns · 7 tasks" for the board header.
#[must_use]
pub fn summary(board: &Board) -> String {
    let columns = match board.columns.len() {
        1 => "1 column".to_owned(),
        n => format!("{n} columns"),
    };
    format!("{columns} · {}", task_count(board.tasks.len()))
}

#[must_use]
pub const fn empty_column_text() -> &'static str {
    "Nothing here yet."
}

/// The second line of a card: the first line of its description.
#[must_use]
pub fn card_detail(task: &Task) -> String {
    first_line(&task.description)
}

/// The line under a task's title in its reader: which column it is in, when
/// it was added, and when it was last changed (only if that differs).
#[must_use]
pub fn reader_lines(board: &Board, task: &Task, time: &dyn Fn(Timestamp) -> String) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(column) = board.columns.iter().find(|c| c.id == task.column) {
        lines.push(format!("In {}", column.name));
    }
    lines.push(format!("Added {}", time(task.created_at)));
    if task.updated_at != task.created_at {
        lines.push(format!("Changed {}", time(task.updated_at)));
    }
    lines
}

/// Which task the reader shows after a board was read. A task that was asked
/// for (`pending`, from a link) wins if it is on the board; otherwise the one
/// already open stays open while it still exists; otherwise the reader closes
/// (`None`): deleting from the reader, or a task that vanished, ends there.
#[must_use]
pub fn reader_after_load(
    board: &Board,
    pending: Option<TaskId>,
    open: Option<TaskId>,
) -> Option<TaskId> {
    let on_board = |id: &TaskId| board.tasks.iter().any(|t| t.id == *id);
    pending.filter(on_board).or_else(|| open.filter(on_board))
}

/// Where a card can go from where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardMoves {
    pub up: bool,
    pub down: bool,
    /// The other columns, left to right, as (id, name).
    pub to_columns: Vec<(ColumnId, String)>,
}

/// What the card menu offers. `None` if the task is not on the board.
#[must_use]
pub fn card_moves(board: &Board, task: TaskId) -> Option<CardMoves> {
    let task = board.tasks.iter().find(|t| t.id == task)?;
    let in_column: Vec<TaskId> = board.tasks_in(task.column).map(|t| t.id).collect();
    let index = in_column.iter().position(|id| *id == task.id)?;
    Some(CardMoves {
        up: index > 0,
        down: index + 1 < in_column.len(),
        to_columns: board
            .columns
            .iter()
            .filter(|c| c.id != task.column)
            .map(|c| (c.id, c.name.to_string()))
            .collect(),
    })
}

/// Which way a column can still move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColumnMoves {
    pub left: bool,
    pub right: bool,
}

#[must_use]
pub fn column_moves(columns: &[Column], column: ColumnId) -> ColumnMoves {
    let index = columns.iter().position(|c| c.id == column);
    ColumnMoves {
        left: index.is_some_and(|i| i > 0),
        right: index.is_some_and(|i| i + 1 < columns.len()),
    }
}

/// Where a dragged item lands when dropped on `target`, as the index the
/// move functions take (an index among the list *without* the dragged item).
/// `after` is whether it was dropped on the far half of `target`. `None` when
/// the drop would not change the order (dropped on itself, or just where it
/// already is), so nothing is written.
///
/// `order` is the target's list as shown; it may or may not contain `dragged`
/// (a card dragged in from another column is not in it).
#[must_use]
pub fn drop_index<T: Copy + PartialEq>(
    order: &[T],
    dragged: T,
    target: T,
    after: bool,
) -> Option<usize> {
    if dragged == target {
        return None;
    }
    let without: Vec<T> = order
        .iter()
        .copied()
        .filter(|item| *item != dragged)
        .collect();
    let index = without.iter().position(|item| *item == target)? + usize::from(after);
    changes_order(order, dragged, index).then_some(index)
}

/// Dropping `dragged` at the end of `order` (on the empty part of a column).
/// The index is "past the end", which the move functions read as "last".
/// `None` when it is already last.
#[must_use]
pub fn drop_at_end<T: Copy + PartialEq>(order: &[T], dragged: T) -> Option<usize> {
    changes_order(order, dragged, order.len()).then_some(usize::MAX)
}

/// Whether placing `item` at `index` would reorder `order`.
fn changes_order<T: Copy + PartialEq>(order: &[T], item: T, index: usize) -> bool {
    let mut after = order.to_vec();
    devledger_application::kanban::place(&mut after, item, index);
    after != order
}

/// Whether a drop at `position` along a widget of `extent` is on its far half.
#[must_use]
pub fn is_far_half(position: f64, extent: f64) -> bool {
    position >= extent / 2.0
}

/// How far to scroll (negative: back) while something is dragged at
/// `position` along a view of `extent`: nothing in the middle, faster the
/// closer to an edge.
#[must_use]
pub fn edge_scroll_delta(position: f64, extent: f64) -> f64 {
    const MARGIN: f64 = 48.0;
    const MAX_STEP: f64 = 28.0;
    let near_start = position < MARGIN;
    let near_end = position > extent - MARGIN;
    // In a view too small for two margins, the closer edge wins.
    if near_start && (!near_end || position < extent - position) {
        -MAX_STEP * ((MARGIN - position) / MARGIN).clamp(0.0, 1.0)
    } else if near_end {
        MAX_STEP * ((position - (extent - MARGIN)) / MARGIN).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// A drop-down's options, where the first is "none" and a form submits the
/// chosen index as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choices<T> {
    options: Vec<(String, Option<T>)>,
    selected: usize,
}

impl<T: Copy + PartialEq> Choices<T> {
    /// `items` are the things on offer. `current` is what the task already
    /// names; it stays selectable (and starts selected) even if `items` does
    /// not list it, so saving never silently drops a link.
    #[must_use]
    pub fn new(none_label: &str, items: &[(T, String)], current: Option<(T, String)>) -> Self {
        let mut options: Vec<(String, Option<T>)> = vec![(none_label.to_owned(), None)];
        options.extend(items.iter().map(|(id, label)| (label.clone(), Some(*id))));
        let mut selected = 0;
        if let Some((id, label)) = current {
            selected = if let Some(i) = options.iter().position(|(_, o)| *o == Some(id)) {
                i
            } else {
                options.push((format!("{label} (not offered here)"), Some(id)));
                options.len() - 1
            };
        }
        Self { options, selected }
    }

    #[must_use]
    pub fn labels(&self) -> Vec<String> {
        self.options
            .iter()
            .map(|(label, _)| label.clone())
            .collect()
    }

    #[must_use]
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// The thing behind the index a form submitted as text. Anything that is
    /// not a valid index means none: nothing is guessed.
    #[must_use]
    pub fn chosen(&self, submitted: &str) -> Option<T> {
        let index: usize = submitted.trim().parse().ok()?;
        self.options.get(index).and_then(|(_, id)| *id)
    }
}

/// The journal entries a task form offers: those that belong to the project
/// (name it, or name one of its repositories), newest change first, at most
/// [`MAX_ENTRY_CHOICES`]. Titles are not unique, so each carries its date.
#[must_use]
pub fn entry_items(
    entries: &[JournalEntry],
    project: ProjectId,
    project_repositories: &[RepositoryId],
    time: &dyn Fn(Timestamp) -> String,
) -> Vec<(JournalEntryId, String)> {
    let mut belonging: Vec<&JournalEntry> = entries
        .iter()
        .filter(|e| {
            e.project == Some(project)
                || e.repository
                    .is_some_and(|r| project_repositories.contains(&r))
        })
        .collect();
    belonging.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.id.to_string().cmp(&b.id.to_string()))
    });
    belonging
        .into_iter()
        .take(MAX_ENTRY_CHOICES)
        .map(|e| (e.id, format!("{} · {}", e.title, time(e.updated_at))))
        .collect()
}

/// The project's decisions, by number.
#[must_use]
pub fn decision_items(decisions: &[Decision], project: ProjectId) -> Vec<(DecisionId, String)> {
    let mut mine: Vec<&Decision> = decisions.iter().filter(|d| d.project == project).collect();
    mine.sort_by_key(|d| d.number);
    mine.into_iter()
        .map(|d| (d.id, decision_label(d)))
        .collect()
}

/// The task form: a title, details, and one drop-down for each kind of link
/// that has something to choose from. A drop-down with nothing to offer (and
/// no current link to keep) is left out, so the form is not cluttered.
#[derive(Debug, Clone)]
pub struct TaskForm {
    repository: Option<Choices<RepositoryId>>,
    entry: Option<Choices<JournalEntryId>>,
    decision: Option<Choices<DecisionId>>,
}

/// Keeps a drop-down only if it offers more than "none".
fn worth_showing<T: Copy + PartialEq>(choices: Choices<T>) -> Option<Choices<T>> {
    (choices.labels().len() > 1).then_some(choices)
}

impl TaskForm {
    /// `current` is what the task being edited already names (all `None`
    /// for a new task); `names` words the links that the lists do not offer.
    #[must_use]
    pub fn new(
        repositories: &[(RepositoryId, String)],
        entries: &[(JournalEntryId, String)],
        decisions: &[(DecisionId, String)],
        current: &TaskInput,
        names: &LinkNames,
    ) -> Self {
        let repository = current.repository.map(|id| {
            let name = names.repositories.get(&id).cloned();
            (id, name.unwrap_or_else(|| "Unknown repository".to_owned()))
        });
        let entry = current.journal_entry.map(|id| {
            let title = names.entries.get(&id).cloned();
            (id, title.unwrap_or_else(|| "Unknown note".to_owned()))
        });
        let decision = current.decision.map(|id| {
            let label = names.decisions.get(&id).cloned();
            (id, label.unwrap_or_else(|| "Unknown decision".to_owned()))
        });
        Self {
            repository: worth_showing(Choices::new("No repository", repositories, repository)),
            entry: worth_showing(Choices::new("No note", entries, entry)),
            decision: worth_showing(Choices::new("No decision", decisions, decision)),
        }
    }

    /// The form's fields, in the order [`read`](Self::read) expects.
    #[must_use]
    pub fn fields(&self, initial: &TaskInput) -> Vec<FieldSpec> {
        let mut fields = vec![
            FieldSpec::single_line("Title", initial.title.clone()),
            FieldSpec::markdown("Details (optional)", initial.description.clone()),
        ];
        if let Some(c) = &self.repository {
            fields.push(FieldSpec::choice_selected(
                "Repository (optional)",
                c.labels(),
                c.selected(),
            ));
        }
        if let Some(c) = &self.entry {
            fields.push(FieldSpec::choice_selected(
                "Note (optional)",
                c.labels(),
                c.selected(),
            ));
        }
        if let Some(c) = &self.decision {
            fields.push(FieldSpec::choice_selected(
                "Decision (optional)",
                c.labels(),
                c.selected(),
            ));
        }
        fields
    }

    /// What was submitted, applied to `base`. A link whose drop-down was not
    /// shown keeps `base`'s value; a shown one takes the chosen value.
    #[must_use]
    pub fn read(&self, values: &[String], base: &TaskInput) -> TaskInput {
        let mut input = base.clone();
        input.title = values.first().cloned().unwrap_or_default();
        input.description = values.get(1).cloned().unwrap_or_default();
        let mut next = 2;
        let mut take = || {
            let value = values.get(next).map_or("", String::as_str);
            next += 1;
            value.to_owned()
        };
        if let Some(c) = &self.repository {
            input.repository = c.chosen(&take());
        }
        if let Some(c) = &self.entry {
            input.journal_entry = c.chosen(&take());
        }
        if let Some(c) = &self.decision {
            input.decision = c.chosen(&take());
        }
        input
    }
}

#[cfg(test)]
mod tests {
    use devledger_application::kanban::Board;
    use devledger_domain::decisions::{DecisionInput, DecisionNumber};
    use devledger_domain::journal::EntryInput;
    use devledger_domain::kanban::TaskInput;

    use super::*;

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_unix_millis(ms)
    }

    fn time(t: Timestamp) -> String {
        format!("@{}", t.unix_millis())
    }

    fn column(project: ProjectId, name: &str) -> Column {
        Column::create(project, name, at(1)).unwrap()
    }

    fn task(column: ColumnId, title: &str) -> Task {
        Task::create(
            column,
            &TaskInput {
                title: title.to_owned(),
                ..TaskInput::default()
            },
            at(1),
        )
        .unwrap()
    }

    fn sample() -> (Board, Vec<TaskId>) {
        let p = ProjectId::generate();
        let columns = vec![column(p, "A"), column(p, "B"), column(p, "C")];
        let tasks = vec![
            task(columns[0].id, "a1"),
            task(columns[0].id, "a2"),
            task(columns[0].id, "a3"),
            task(columns[1].id, "b1"),
        ];
        let ids = tasks.iter().map(|t| t.id).collect();
        (Board { columns, tasks }, ids)
    }

    #[test]
    fn the_reader_names_the_column_and_shows_a_change_only_if_there_is_one() {
        let (board, ids) = sample();
        let untouched = board.tasks.iter().find(|t| t.id == ids[3]).unwrap();
        assert_eq!(reader_lines(&board, untouched, &time), ["In B", "Added @1"]);
        let mut edited = untouched.clone();
        edited.updated_at = at(9);
        assert_eq!(
            reader_lines(&board, &edited, &time),
            ["In B", "Added @1", "Changed @9"]
        );
        let mut homeless = untouched.clone();
        homeless.column = ColumnId::generate();
        assert_eq!(reader_lines(&board, &homeless, &time), ["Added @1"]);
    }

    #[test]
    fn after_a_load_the_reader_shows_the_asked_for_task_else_the_open_one_else_closes() {
        let (board, ids) = sample();
        let gone = TaskId::generate();
        // A task asked for by a link wins over the one open.
        assert_eq!(
            reader_after_load(&board, Some(ids[2]), Some(ids[0])),
            Some(ids[2])
        );
        // An asked-for task that is not on the board falls back to the open one.
        assert_eq!(
            reader_after_load(&board, Some(gone), Some(ids[0])),
            Some(ids[0])
        );
        // The open one stays while it exists...
        assert_eq!(reader_after_load(&board, None, Some(ids[1])), Some(ids[1]));
        // ...and the reader closes when it is gone, or nothing was open.
        assert_eq!(reader_after_load(&board, None, Some(gone)), None);
        assert_eq!(reader_after_load(&board, None, None), None);
    }

    #[test]
    fn counts_are_worded_in_plain_english() {
        assert_eq!(task_count(0), "No tasks");
        assert_eq!(task_count(1), "1 task");
        assert_eq!(task_count(7), "7 tasks");
        let (board, _) = sample();
        assert_eq!(summary(&board), "3 columns · 4 tasks");
        let single = Board {
            columns: vec![board.columns[0].clone()],
            tasks: vec![],
        };
        assert_eq!(summary(&single), "1 column · No tasks");
    }

    #[test]
    fn the_first_card_cannot_go_up_and_the_last_cannot_go_down() {
        let (board, ids) = sample();
        let first = card_moves(&board, ids[0]).unwrap();
        assert!(!first.up && first.down);
        let middle = card_moves(&board, ids[1]).unwrap();
        assert!(middle.up && middle.down);
        let last = card_moves(&board, ids[2]).unwrap();
        assert!(last.up && !last.down);
        let alone = card_moves(&board, ids[3]).unwrap();
        assert!(!alone.up && !alone.down, "a card alone in its column");
        assert_eq!(card_moves(&board, TaskId::generate()), None);
    }

    #[test]
    fn a_card_can_go_to_every_other_column_in_order() {
        let (board, ids) = sample();
        let moves = card_moves(&board, ids[3]).unwrap();
        let names: Vec<_> = moves.to_columns.iter().map(|(_, n)| n.as_str()).collect();
        assert_eq!(names, ["A", "C"]);
        assert!(
            moves
                .to_columns
                .iter()
                .all(|(id, _)| *id != board.columns[1].id)
        );
    }

    #[test]
    fn the_end_columns_cannot_move_outward() {
        let (board, _) = sample();
        let c = &board.columns;
        assert_eq!(
            column_moves(c, c[0].id),
            ColumnMoves {
                left: false,
                right: true
            }
        );
        assert_eq!(
            column_moves(c, c[1].id),
            ColumnMoves {
                left: true,
                right: true
            }
        );
        assert_eq!(
            column_moves(c, c[2].id),
            ColumnMoves {
                left: true,
                right: false
            }
        );
        assert_eq!(
            column_moves(&c[..1], c[0].id),
            ColumnMoves {
                left: false,
                right: false
            }
        );
        assert_eq!(
            column_moves(c, ColumnId::generate()),
            ColumnMoves {
                left: false,
                right: false
            }
        );
    }

    #[test]
    fn links_show_in_a_fixed_order_with_their_names() {
        let (repo, entry, adr) = (
            RepositoryId::generate(),
            JournalEntryId::generate(),
            DecisionId::generate(),
        );
        let mut t = task(ColumnId::generate(), "x");
        t.repository = Some(repo);
        t.journal_entry = Some(entry);
        t.decision = Some(adr);
        let mut names = LinkNames::default();
        names.repositories.insert(repo, "moon".to_owned());
        names.entries.insert(entry, "Why".to_owned());
        names.decisions.insert(adr, "ADR 3 · Use SQLite".to_owned());
        let links = card_links(&t, &names);
        let labels: Vec<_> = links.iter().map(|l| l.label.as_str()).collect();
        assert_eq!(
            labels,
            ["Repository · moon", "Note · Why", "ADR 3 · Use SQLite"]
        );
        assert_eq!(links[0].target, SearchTarget::Repository(repo));
        assert_eq!(links[1].target, SearchTarget::JournalEntry(entry));
        assert_eq!(links[2].target, SearchTarget::Decision(adr));
    }

    #[test]
    fn a_link_whose_name_is_unknown_still_shows() {
        let mut t = task(ColumnId::generate(), "x");
        t.repository = Some(RepositoryId::generate());
        t.journal_entry = Some(JournalEntryId::generate());
        t.decision = Some(DecisionId::generate());
        let links = card_links(&t, &LinkNames::default());
        let labels: Vec<_> = links.iter().map(|l| l.label.as_str()).collect();
        assert_eq!(labels, ["Repository", "Note", "Decision"]);
        assert!(card_links(&task(ColumnId::generate(), "plain"), &LinkNames::default()).is_empty());
    }

    #[test]
    fn a_repository_really_named_repository_is_still_labelled_with_its_name() {
        let repo = RepositoryId::generate();
        let mut t = task(ColumnId::generate(), "x");
        t.repository = Some(repo);
        let mut names = LinkNames::default();
        names.repositories.insert(repo, "Repository".to_owned());
        // Same words as the fallback; the link and its target are what matter.
        let links = card_links(&t, &names);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target, SearchTarget::Repository(repo));
    }

    #[test]
    fn the_card_detail_is_the_first_line_of_the_description() {
        let mut t = task(ColumnId::generate(), "x");
        assert_eq!(card_detail(&t), "");
        t.description = "\n  first line  \nsecond".to_owned();
        assert_eq!(card_detail(&t), "first line");
    }

    #[test]
    fn choices_start_on_none_and_read_the_submitted_index() {
        let (a, b) = (RepositoryId::generate(), RepositoryId::generate());
        let items = vec![(a, "alpha".to_owned()), (b, "beta".to_owned())];
        let choices = Choices::new("No repository", &items, None);
        assert_eq!(choices.labels(), ["No repository", "alpha", "beta"]);
        assert_eq!(choices.selected(), 0);
        assert_eq!(choices.chosen("0"), None);
        assert_eq!(choices.chosen("1"), Some(a));
        assert_eq!(choices.chosen(" 2 "), Some(b));
        for bad in ["3", "-1", "", "x", "99999999999999999999"] {
            assert_eq!(choices.chosen(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_current_choice_starts_selected_and_is_never_lost() {
        let (a, b, gone) = (
            RepositoryId::generate(),
            RepositoryId::generate(),
            RepositoryId::generate(),
        );
        let items = vec![(a, "alpha".to_owned()), (b, "beta".to_owned())];
        let on_offer = Choices::new("None", &items, Some((b, "beta".to_owned())));
        assert_eq!((on_offer.selected(), on_offer.labels().len()), (2, 3));
        let missing = Choices::new("None", &items, Some((gone, "old".to_owned())));
        assert_eq!(missing.labels().len(), 4);
        assert_eq!(missing.selected(), 3);
        assert_eq!(missing.labels()[3], "old (not offered here)");
        assert_eq!(missing.chosen("3"), Some(gone));
    }

    fn entry(
        title: &str,
        project: Option<ProjectId>,
        repo: Option<RepositoryId>,
        ms: i64,
    ) -> JournalEntry {
        JournalEntry::create(
            &EntryInput {
                title: title.to_owned(),
                project,
                repository: repo,
                ..EntryInput::default()
            },
            at(ms),
        )
        .unwrap()
    }

    #[test]
    fn entries_on_offer_belong_to_the_project_newest_first() {
        let (p, other) = (ProjectId::generate(), ProjectId::generate());
        let (linked, unlinked) = (RepositoryId::generate(), RepositoryId::generate());
        let entries = vec![
            entry("old", Some(p), None, 10),
            entry("via repo", None, Some(linked), 30),
            entry("elsewhere", Some(other), None, 40),
            entry("by other repo", None, Some(unlinked), 50),
            entry("nobody's", None, None, 60),
            entry("new", Some(p), None, 20),
        ];
        let items = entry_items(&entries, p, &[linked], &time);
        let labels: Vec<_> = items.iter().map(|(_, l)| l.as_str()).collect();
        assert_eq!(labels, ["via repo · @30", "new · @20", "old · @10"]);
    }

    #[test]
    fn at_most_fifty_entries_are_offered() {
        let p = ProjectId::generate();
        let entries: Vec<_> = (0..80)
            .map(|n| entry(&format!("e{n}"), Some(p), None, n))
            .collect();
        let items = entry_items(&entries, p, &[], &time);
        assert_eq!(items.len(), MAX_ENTRY_CHOICES);
        assert!(items[0].1.starts_with("e79"), "newest first");
        assert!(items[49].1.starts_with("e30"));
    }

    #[test]
    fn decisions_on_offer_are_the_projects_by_number() {
        let (p, other) = (ProjectId::generate(), ProjectId::generate());
        let make = |title: &str, project: ProjectId, number: u32| {
            Decision::create(
                &DecisionInput {
                    title: title.to_owned(),
                    project: Some(project),
                    ..DecisionInput::default()
                },
                DecisionNumber::new(number).unwrap(),
                at(1),
            )
            .unwrap()
        };
        let decisions = vec![
            make("Second", p, 2),
            make("Foreign", other, 1),
            make("First", p, 1),
        ];
        let labels: Vec<_> = decision_items(&decisions, p)
            .into_iter()
            .map(|(_, l)| l)
            .collect();
        assert_eq!(labels, ["ADR 1 · First", "ADR 2 · Second"]);
    }

    #[test]
    fn the_form_leaves_out_drop_downs_with_nothing_to_choose() {
        let none = TaskForm::new(&[], &[], &[], &TaskInput::default(), &LinkNames::default());
        assert_eq!(none.fields(&TaskInput::default()).len(), 2);

        let repo = RepositoryId::generate();
        let some = TaskForm::new(
            &[(repo, "moon".to_owned())],
            &[],
            &[],
            &TaskInput::default(),
            &LinkNames::default(),
        );
        assert_eq!(some.fields(&TaskInput::default()).len(), 3);
    }

    #[test]
    fn a_link_the_lists_do_not_offer_still_gets_a_drop_down() {
        let entry = JournalEntryId::generate();
        let current = TaskInput {
            journal_entry: Some(entry),
            ..TaskInput::default()
        };
        let mut names = LinkNames::default();
        names.entries.insert(entry, "Old note".to_owned());
        let form = TaskForm::new(&[], &[], &[], &current, &names);
        assert_eq!(form.fields(&current).len(), 3);
        // Submitting the form unchanged keeps the link.
        let values = vec!["T".to_owned(), String::new(), "1".to_owned()];
        assert_eq!(form.read(&values, &current).journal_entry, Some(entry));
        // Choosing "No note" drops it.
        let values = vec!["T".to_owned(), String::new(), "0".to_owned()];
        assert_eq!(form.read(&values, &current).journal_entry, None);
    }

    #[test]
    fn submitted_values_are_read_by_position_whichever_drop_downs_show() {
        let (repo, adr) = (RepositoryId::generate(), DecisionId::generate());
        // No note drop-down: the decision's value follows the repository's.
        let form = TaskForm::new(
            &[(repo, "moon".to_owned())],
            &[],
            &[(adr, "ADR 1 · Use SQLite".to_owned())],
            &TaskInput::default(),
            &LinkNames::default(),
        );
        let values = ["  Title ", "details", "1", "1"]
            .map(str::to_owned)
            .to_vec();
        let input = form.read(&values, &TaskInput::default());
        assert_eq!(input.title, "  Title ");
        assert_eq!(input.description, "details");
        assert_eq!(input.repository, Some(repo));
        assert_eq!(input.decision, Some(adr));
        assert_eq!(input.journal_entry, None);
    }

    #[test]
    fn all_three_drop_downs_are_read_in_the_order_they_are_shown() {
        let (repo, entry, adr) = (
            RepositoryId::generate(),
            JournalEntryId::generate(),
            DecisionId::generate(),
        );
        let (other_entry, other_adr) = (JournalEntryId::generate(), DecisionId::generate());
        let form = TaskForm::new(
            &[(repo, "moon".to_owned())],
            &[(entry, "one".to_owned()), (other_entry, "two".to_owned())],
            &[(other_adr, "ADR 1".to_owned()), (adr, "ADR 2".to_owned())],
            &TaskInput::default(),
            &LinkNames::default(),
        );
        assert_eq!(
            form.fields(&TaskInput::default()).len(),
            5,
            "title, details and three drop-downs"
        );
        // Repository option 1, note option 2, decision option 1: each value
        // differs, so reading them in another order gives another result.
        let values = ["T", "", "1", "2", "1"].map(str::to_owned).to_vec();
        let input = form.read(&values, &TaskInput::default());
        assert_eq!(input.repository, Some(repo));
        assert_eq!(input.journal_entry, Some(other_entry));
        assert_eq!(input.decision, Some(other_adr));
        assert_ne!(input.decision, Some(adr));
    }

    #[test]
    fn a_hidden_drop_down_keeps_the_base_value_and_short_input_is_safe() {
        let form = TaskForm::new(&[], &[], &[], &TaskInput::default(), &LinkNames::default());
        let base = TaskInput {
            repository: Some(RepositoryId::generate()),
            ..TaskInput::default()
        };
        assert_eq!(
            form.read(&["x".to_owned(), String::new()], &base)
                .repository,
            base.repository
        );
        let empty = form.read(&[], &base);
        assert_eq!((empty.title.as_str(), empty.description.as_str()), ("", ""));
        let repo = RepositoryId::generate();
        let shown = TaskForm::new(
            &[(repo, "moon".to_owned())],
            &[],
            &[],
            &TaskInput::default(),
            &LinkNames::default(),
        );
        assert_eq!(
            shown
                .read(&["x".to_owned(), String::new()], &TaskInput::default())
                .repository,
            None
        );
    }

    #[test]
    fn dropping_before_or_after_a_card_picks_the_right_index() {
        let order = [1, 2, 3, 4];
        // From another column (9 is not in the list).
        assert_eq!(drop_index(&order, 9, 3, false), Some(2));
        assert_eq!(drop_index(&order, 9, 3, true), Some(3));
        assert_eq!(drop_index(&order, 9, 1, false), Some(0));
        assert_eq!(drop_index(&order, 9, 4, true), Some(4));
    }

    #[test]
    fn dropping_within_a_column_counts_the_list_without_the_dragged_card() {
        let order = [1, 2, 3, 4];
        // Card 1 onto the far half of 3: it ends up between 3 and 4.
        assert_eq!(drop_index(&order, 1, 3, true), Some(2));
        // Card 1 onto the near half of 3: between 2 and 3.
        assert_eq!(drop_index(&order, 1, 3, false), Some(1));
        // Card 4 onto the near half of 2: between 1 and 2.
        assert_eq!(drop_index(&order, 4, 2, false), Some(1));
        assert_eq!(drop_index(&order, 4, 1, false), Some(0));
        // The index really produces that order.
        for (dragged, target, after) in [(1, 3, true), (1, 3, false), (4, 2, false), (2, 4, true)] {
            let index = drop_index(&order, dragged, target, after).unwrap();
            let mut result = order.to_vec();
            devledger_application::kanban::place(&mut result, dragged, index);
            let at = |x| result.iter().position(|v| *v == x).unwrap();
            if after {
                assert_eq!(at(dragged), at(target) + 1, "{dragged} after {target}");
            } else {
                assert_eq!(at(dragged) + 1, at(target), "{dragged} before {target}");
            }
        }
    }

    #[test]
    fn a_drop_that_changes_nothing_is_none() {
        let order = [1, 2, 3];
        assert_eq!(drop_index(&order, 2, 2, false), None, "onto itself");
        assert_eq!(
            drop_index(&order, 2, 3, false),
            None,
            "already just before 3"
        );
        assert_eq!(drop_index(&order, 2, 1, true), None, "already just after 1");
        assert_eq!(
            drop_index(&order, 9, 7, true),
            None,
            "target not in the list"
        );
        assert_eq!(drop_at_end(&order, 3), None, "already last");
        assert_eq!(drop_at_end(&order, 1), Some(usize::MAX));
        assert_eq!(
            drop_at_end(&order, 9),
            Some(usize::MAX),
            "from another column"
        );
        assert_eq!(
            drop_at_end(&[], 9),
            Some(usize::MAX),
            "into an empty column"
        );
    }

    #[test]
    fn the_far_half_starts_at_the_middle() {
        assert!(!is_far_half(49.9, 100.0));
        assert!(is_far_half(50.0, 100.0));
        assert!(is_far_half(99.0, 100.0));
        assert!(!is_far_half(0.0, 100.0));
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn scrolling_happens_only_near_an_edge_and_speeds_up_towards_it() {
        let extent = 400.0;
        assert!(close(edge_scroll_delta(200.0, extent), 0.0));
        assert!(
            close(edge_scroll_delta(48.0, extent), 0.0),
            "margin starts below 48"
        );
        assert!(close(edge_scroll_delta(352.0, extent), 0.0));
        assert!(
            edge_scroll_delta(30.0, extent) < 0.0,
            "near the start: back"
        );
        assert!(
            edge_scroll_delta(370.0, extent) > 0.0,
            "near the end: forward"
        );
        assert!(
            edge_scroll_delta(5.0, extent) < edge_scroll_delta(30.0, extent),
            "faster at the edge"
        );
        assert!(edge_scroll_delta(395.0, extent) > edge_scroll_delta(370.0, extent));
        assert!(
            (edge_scroll_delta(0.0, extent) + 28.0).abs() < 1e-9,
            "full speed at the edge"
        );
        assert!(
            (edge_scroll_delta(-20.0, extent) + 28.0).abs() < 1e-9,
            "never faster than the maximum"
        );
        assert!((edge_scroll_delta(500.0, extent) - 28.0).abs() < 1e-9);
    }

    #[test]
    fn a_view_too_small_for_two_margins_scrolls_towards_the_closer_edge() {
        assert!(edge_scroll_delta(20.0, 80.0) < 0.0);
        assert!(edge_scroll_delta(60.0, 80.0) > 0.0);
        // Both margins overlap here (a 60 px view), so the closer edge decides.
        assert!(edge_scroll_delta(20.0, 60.0) < 0.0);
        assert!(edge_scroll_delta(40.0, 60.0) > 0.0);
    }
}
