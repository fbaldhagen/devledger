//! The "Show…" menu of the Overview's recent-commits card (pure logic; no
//! widgets): which repositories can be ticked, what the menu's state
//! becomes as a setting, and how the card describes what it shows.

use std::collections::{HashMap, HashSet};

use devledger_application::overview::{
    COMMITS_PER_CHECKOUT_CHOICES, CommitSources, RECENT_COMMITS_CHOICES, RecentCommitSettings,
    StoredOverview,
};
use devledger_domain::repositories::LocalCheckoutId;

use crate::overview::{checkout_label, repository_names};
use crate::text::count;

/// A checkout the person can tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceChoice {
    pub id: LocalCheckoutId,
    /// The checkout's name; with its folder when two checkouts share a name.
    pub label: String,
}

/// Every registered checkout, by name. Whether Git can read it now does not
/// matter here: the choice is about what the person wants to follow.
#[must_use]
pub fn source_choices(stored: &StoredOverview) -> Vec<SourceChoice> {
    let names = repository_names(stored);
    let found: Vec<(LocalCheckoutId, String, String)> = stored
        .checkouts
        .iter()
        .map(|checkout| {
            (
                checkout.id,
                checkout_label(checkout, &names),
                checkout.path.display().to_string(),
            )
        })
        .collect();
    let mut uses: HashMap<&str, usize> = HashMap::new();
    for (_, name, _) in &found {
        *uses.entry(name.as_str()).or_default() += 1;
    }
    let mut choices: Vec<(SourceChoice, String)> = found
        .iter()
        .map(|(id, name, path)| {
            let label = if uses.get(name.as_str()).copied().unwrap_or(0) > 1 {
                format!("{name} · {path}")
            } else {
                name.clone()
            };
            (SourceChoice { id: *id, label }, path.clone())
        })
        .collect();
    choices.sort_by(|(a, a_path), (b, b_path)| {
        a.label
            .to_lowercase()
            .cmp(&b.label.to_lowercase())
            .then_with(|| a_path.cmp(b_path))
            .then_with(|| a.id.to_string().cmp(&b.id.to_string()))
    });
    choices.into_iter().map(|(choice, _)| choice).collect()
}

/// "1 repository", "3 repositories".
fn repositories(n: usize) -> String {
    let n = u32::try_from(n).unwrap_or(u32::MAX);
    if n == 1 {
        "1 repository".to_owned()
    } else {
        format!("{n} repositories")
    }
}

/// How many of `choices` the settings include.
fn included(settings: &RecentCommitSettings, choices: &[SourceChoice]) -> usize {
    choices
        .iter()
        .filter(|choice| settings.sources().includes(choice.id))
        .count()
}

/// What the card's caption says after its `Live` chip: the numbers and where
/// they come from.
#[must_use]
pub fn caption(settings: &RecentCommitSettings, choices: &[SourceChoice]) -> String {
    let numbers = format!(
        "newest {}, up to {} from each repository",
        count(
            u32::try_from(settings.total()).unwrap_or(u32::MAX),
            "commit"
        ),
        settings.per_checkout()
    );
    let scope = match settings.sources() {
        CommitSources::All => "from all repositories".to_owned(),
        CommitSources::Chosen(_) => match included(settings, choices) {
            0 => "no repositories chosen".to_owned(),
            n => format!("from {} of {}", n, repositories(choices.len())),
        },
    };
    format!("Live · {numbers} · {scope}")
}

/// What an empty card says.
#[must_use]
pub fn empty_text(settings: &RecentCommitSettings, choices: &[SourceChoice]) -> &'static str {
    match settings.sources() {
        CommitSources::All => "No commits found in the local repositories.",
        CommitSources::Chosen(_) if included(settings, choices) == 0 => {
            "No repositories are chosen. Use Show… to pick some."
        }
        CommitSources::Chosen(_) => "No commits found in the chosen repositories.",
    }
}

/// The labels of the "per repository" menu, in the order of the choices.
#[must_use]
pub fn per_checkout_labels() -> Vec<String> {
    COMMITS_PER_CHECKOUT_CHOICES
        .iter()
        .map(|n| count(u32::try_from(*n).unwrap_or(u32::MAX), "commit"))
        .collect()
}

/// The labels of the "in all" menu, in the order of the choices.
#[must_use]
pub fn total_labels() -> Vec<String> {
    RECENT_COMMITS_CHOICES
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// Where a value sits among the choices (the menu's selected row).
#[must_use]
pub fn position(choices: &[usize], value: usize) -> Option<usize> {
    choices.iter().position(|choice| *choice == value)
}

/// What the menu shows while it is open. It is turned into a setting only
/// when the menu closes, so each tick costs nothing until then.
///
/// The ticks are kept even while "all repositories" is chosen, so switching
/// back and forth never loses them: ticking is not undone by looking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuState {
    per_checkout: usize,
    total: usize,
    all: bool,
    ticked: HashSet<LocalCheckoutId>,
}

impl MenuState {
    /// The menu as it opens. With "all", every checkout starts ticked, so a
    /// switch to "only the ones I tick" changes nothing until a box is
    /// cleared. A choice naming a checkout that is gone drops it.
    #[must_use]
    pub fn new(settings: &RecentCommitSettings, choices: &[SourceChoice]) -> Self {
        let ticked = match settings.sources() {
            CommitSources::All => choices.iter().map(|choice| choice.id).collect(),
            CommitSources::Chosen(chosen) => choices
                .iter()
                .map(|choice| choice.id)
                .filter(|id| chosen.contains(id))
                .collect(),
        };
        Self {
            per_checkout: settings.per_checkout(),
            total: settings.total(),
            all: matches!(settings.sources(), CommitSources::All),
            ticked,
        }
    }

    /// Ignored unless `n` is one of the offered choices.
    pub fn set_per_checkout(&mut self, n: usize) {
        if COMMITS_PER_CHECKOUT_CHOICES.contains(&n) {
            self.per_checkout = n;
        }
    }

    /// Ignored unless `n` is one of the offered choices.
    pub fn set_total(&mut self, n: usize) {
        if RECENT_COMMITS_CHOICES.contains(&n) {
            self.total = n;
        }
    }

    pub fn set_all(&mut self, all: bool) {
        self.all = all;
    }

    #[must_use]
    pub fn is_all(&self) -> bool {
        self.all
    }

    pub fn set_ticked(&mut self, id: LocalCheckoutId, on: bool) {
        if on {
            self.ticked.insert(id);
        } else {
            self.ticked.remove(&id);
        }
    }

    #[must_use]
    pub fn is_ticked(&self, id: LocalCheckoutId) -> bool {
        self.ticked.contains(&id)
    }

    /// The setting this state stands for.
    #[must_use]
    pub fn settings(&self) -> RecentCommitSettings {
        let sources = if self.all {
            CommitSources::All
        } else {
            CommitSources::Chosen(self.ticked.clone())
        };
        RecentCommitSettings::new(self.per_checkout, self.total, sources).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use devledger_application::ports::RemoteSyncState;
    use devledger_domain::common::Timestamp;
    use devledger_domain::repositories::{LocalCheckout, Provider, Repository, RepositoryName};

    use super::*;

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_unix_millis(ms)
    }

    fn stored() -> StoredOverview {
        StoredOverview {
            generated_at: at(1_000),
            projects: vec![],
            repositories: vec![],
            checkouts: vec![],
            links: vec![],
            open_actions: vec![],
            follow_ups: vec![],
            recent_entries: vec![],
            recent_decisions: vec![],
            sync: RemoteSyncState::never(Provider::GitHub),
        }
    }

    fn checkout(path: &str) -> LocalCheckout {
        LocalCheckout::new(path, at(1)).unwrap()
    }

    fn choice(label: &str) -> SourceChoice {
        SourceChoice {
            id: LocalCheckoutId::generate(),
            label: label.to_owned(),
        }
    }

    fn settings(per: usize, total: usize, sources: CommitSources) -> RecentCommitSettings {
        RecentCommitSettings::new(per, total, sources).unwrap()
    }

    fn only(ids: &[LocalCheckoutId]) -> CommitSources {
        CommitSources::Chosen(ids.iter().copied().collect())
    }

    // ---- the list of repositories ----

    #[test]
    fn the_choices_are_every_checkout_sorted_by_name_ignoring_case() {
        let mut s = stored();
        s.checkouts = vec![
            checkout("/dev/zeta"),
            checkout("/dev/Alpha"),
            checkout("/dev/mid"),
        ];
        let labels: Vec<_> = source_choices(&s).into_iter().map(|c| c.label).collect();
        assert_eq!(labels, ["Alpha", "mid", "zeta"]);
    }

    #[test]
    fn a_repository_name_is_used_when_there_is_one() {
        let repository = Repository::new_local(RepositoryName::new("moon").unwrap(), "", at(1));
        let mut c = checkout("/dev/some-folder");
        c.repository_id = Some(repository.id);
        let mut s = stored();
        s.repositories = vec![repository];
        s.checkouts = vec![c];
        assert_eq!(source_choices(&s)[0].label, "moon");
    }

    #[test]
    fn two_checkouts_with_one_name_are_told_apart_by_their_folder() {
        let mut s = stored();
        s.checkouts = vec![
            checkout("/work/app"),
            checkout("/home/me/app"),
            checkout("/home/me/other"),
        ];
        let labels: Vec<_> = source_choices(&s).into_iter().map(|c| c.label).collect();
        assert_eq!(
            labels,
            ["app · /home/me/app", "app · /work/app", "other"],
            "only the shared name gets the folder, and the order is fixed"
        );
    }

    // ---- the state of the menu ----

    #[test]
    fn a_menu_opened_on_all_has_every_box_ticked_and_changes_nothing_by_itself() {
        let choices = [choice("a"), choice("b")];
        let initial = settings(3, 12, CommitSources::All);
        let state = MenuState::new(&initial, &choices);
        assert!(state.is_all());
        assert!(choices.iter().all(|c| state.is_ticked(c.id)));
        assert_eq!(state.settings(), initial);
    }

    #[test]
    fn a_menu_opened_on_a_choice_ticks_only_that_choice() {
        let choices = [choice("a"), choice("b"), choice("c")];
        let initial = settings(5, 20, only(&[choices[1].id]));
        let state = MenuState::new(&initial, &choices);
        assert!(!state.is_all());
        assert_eq!(
            choices
                .iter()
                .map(|c| state.is_ticked(c.id))
                .collect::<Vec<_>>(),
            [false, true, false]
        );
        assert_eq!(state.settings(), initial);
    }

    #[test]
    fn a_checkout_that_is_gone_is_dropped_from_the_choice() {
        let choices = [choice("a")];
        let gone = LocalCheckoutId::generate();
        let state = MenuState::new(&settings(3, 12, only(&[choices[0].id, gone])), &choices);
        assert_eq!(
            state.settings().sources(),
            &only(&[choices[0].id]),
            "the ghost is not carried along"
        );
    }

    #[test]
    fn ticks_are_kept_while_all_is_chosen_and_come_back_with_the_switch() {
        let choices = [choice("a"), choice("b")];
        let mut state = MenuState::new(&settings(3, 12, only(&[choices[0].id])), &choices);
        state.set_all(true);
        assert_eq!(state.settings().sources(), &CommitSources::All);
        state.set_all(false);
        assert_eq!(state.settings().sources(), &only(&[choices[0].id]));
    }

    #[test]
    fn ticking_and_clearing_a_box_changes_only_that_checkout() {
        let choices = [choice("a"), choice("b")];
        let mut state = MenuState::new(&settings(3, 12, CommitSources::All), &choices);
        state.set_all(false);
        state.set_ticked(choices[0].id, false);
        assert_eq!(state.settings().sources(), &only(&[choices[1].id]));
        state.set_ticked(choices[0].id, true);
        state.set_ticked(choices[1].id, false);
        assert_eq!(state.settings().sources(), &only(&[choices[0].id]));
        state.set_ticked(choices[0].id, false);
        assert_eq!(state.settings().sources(), &only(&[]), "nothing is allowed");
    }

    #[test]
    fn only_offered_counts_are_taken() {
        let mut state = MenuState::new(&RecentCommitSettings::default(), &[]);
        state.set_per_checkout(10);
        state.set_total(30);
        assert_eq!(
            (state.settings().per_checkout(), state.settings().total()),
            (10, 30)
        );
        state.set_per_checkout(4);
        state.set_total(7);
        assert_eq!(
            (state.settings().per_checkout(), state.settings().total()),
            (10, 30),
            "a number nobody offers changes nothing"
        );
    }

    // ---- wording ----

    #[test]
    fn the_caption_says_the_numbers_and_the_scope() {
        let choices = [choice("a"), choice("b"), choice("c")];
        assert_eq!(
            caption(&settings(3, 12, CommitSources::All), &choices),
            "Live · newest 12 commits, up to 3 from each repository · from all repositories"
        );
        assert_eq!(
            caption(
                &settings(1, 5, only(&[choices[0].id, choices[2].id])),
                &choices
            ),
            "Live · newest 5 commits, up to 1 from each repository · from 2 of 3 repositories"
        );
        assert!(caption(&settings(3, 12, only(&[])), &choices).ends_with("no repositories chosen"));
        assert!(
            caption(&settings(3, 12, only(&[choices[0].id])), &choices[..1])
                .ends_with("from 1 of 1 repository")
        );
    }

    #[test]
    fn the_caption_counts_only_checkouts_that_still_exist() {
        let choices = [choice("a"), choice("b")];
        let ghost = LocalCheckoutId::generate();
        let text = caption(&settings(3, 12, only(&[choices[0].id, ghost])), &choices);
        assert!(text.ends_with("from 1 of 2 repositories"), "{text}");
        let text = caption(&settings(3, 12, only(&[ghost])), &choices);
        assert!(text.ends_with("no repositories chosen"), "{text}");
    }

    #[test]
    fn an_empty_card_says_why() {
        let choices = [choice("a")];
        assert_eq!(
            empty_text(&settings(3, 12, CommitSources::All), &choices),
            "No commits found in the local repositories."
        );
        assert!(empty_text(&settings(3, 12, only(&[])), &choices).starts_with("No repositories"));
        assert_eq!(
            empty_text(&settings(3, 12, only(&[choices[0].id])), &choices),
            "No commits found in the chosen repositories."
        );
    }

    #[test]
    fn the_menus_list_the_offered_numbers_in_order() {
        assert_eq!(
            per_checkout_labels(),
            [
                "1 commit",
                "2 commits",
                "3 commits",
                "5 commits",
                "10 commits"
            ]
        );
        assert_eq!(total_labels(), ["5", "8", "12", "20", "30"]);
        assert_eq!(position(&COMMITS_PER_CHECKOUT_CHOICES, 5), Some(3));
        assert_eq!(position(&RECENT_COMMITS_CHOICES, 13), None);
    }
}
