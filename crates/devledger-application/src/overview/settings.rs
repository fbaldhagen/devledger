//! What the "Recent commits" card shows: how many commits, from which
//! checkouts.
//!
//! The counts come from short menus, so a stored value nobody offers
//! (hand-edited, or left by another version) can never reach a Git process.
//! The values are stored as three independent preference keys; every one of
//! them is valid on its own, so a write that stops half way still leaves
//! usable settings.

use std::collections::HashSet;
use std::path::PathBuf;

use devledger_domain::repositories::LocalCheckoutId;

/// Commits read from each checkout: the choices on offer.
pub const COMMITS_PER_CHECKOUT_CHOICES: [usize; 5] = [1, 2, 3, 5, 10];
/// Commits listed in all: the choices on offer.
pub const RECENT_COMMITS_CHOICES: [usize; 5] = [5, 8, 12, 20, 30];
/// What applies until the person chooses.
pub const DEFAULT_COMMITS_PER_CHECKOUT: usize = 3;
pub const DEFAULT_RECENT_COMMITS: usize = 12;

const SOURCES_ALL: &str = "all";
const SOURCES_CHOSEN_PREFIX: &str = "chosen:";

/// Which checkouts recent commits are read from.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CommitSources {
    /// Every readable checkout. This includes checkouts registered later.
    #[default]
    All,
    /// Only these. A checkout registered later is *not* added by itself, and
    /// an empty choice is allowed: it shows no commits at all.
    Chosen(HashSet<LocalCheckoutId>),
}

impl CommitSources {
    /// Whether commits are read from `checkout`.
    #[must_use]
    pub fn includes(&self, checkout: LocalCheckoutId) -> bool {
        match self {
            Self::All => true,
            Self::Chosen(chosen) => chosen.contains(&checkout),
        }
    }

    /// The stored text: `all`, or `chosen:` and the ids in a fixed order.
    #[must_use]
    pub fn encode(&self) -> String {
        match self {
            Self::All => SOURCES_ALL.to_owned(),
            Self::Chosen(chosen) => {
                let mut ids: Vec<String> = chosen.iter().map(ToString::to_string).collect();
                ids.sort();
                format!("{SOURCES_CHOSEN_PREFIX}{}", ids.join(","))
            }
        }
    }

    /// Reads stored text. Anything that is not exactly what [`encode`]
    /// writes means "all": a damaged value must not hide commits.
    ///
    /// [`encode`]: Self::encode
    #[must_use]
    pub fn decode(text: &str) -> Self {
        let Some(list) = text.strip_prefix(SOURCES_CHOSEN_PREFIX) else {
            return Self::All;
        };
        if list.is_empty() {
            return Self::Chosen(HashSet::new());
        }
        let mut chosen = HashSet::new();
        for part in list.split(',') {
            match part.parse::<LocalCheckoutId>() {
                Ok(id) => {
                    chosen.insert(id);
                }
                Err(_) => return Self::All,
            }
        }
        Self::Chosen(chosen)
    }
}

/// How many recent commits to read and from where. Only offered counts can
/// be built, so the type itself says the values are acceptable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentCommitSettings {
    per_checkout: usize,
    total: usize,
    sources: CommitSources,
}

impl Default for RecentCommitSettings {
    fn default() -> Self {
        Self {
            per_checkout: DEFAULT_COMMITS_PER_CHECKOUT,
            total: DEFAULT_RECENT_COMMITS,
            sources: CommitSources::All,
        }
    }
}

impl RecentCommitSettings {
    /// `None` unless both counts are among the offered choices.
    #[must_use]
    pub fn new(per_checkout: usize, total: usize, sources: CommitSources) -> Option<Self> {
        (COMMITS_PER_CHECKOUT_CHOICES.contains(&per_checkout)
            && RECENT_COMMITS_CHOICES.contains(&total))
        .then_some(Self {
            per_checkout,
            total,
            sources,
        })
    }

    #[must_use]
    pub fn per_checkout(&self) -> usize {
        self.per_checkout
    }

    #[must_use]
    pub fn total(&self) -> usize {
        self.total
    }

    #[must_use]
    pub fn sources(&self) -> &CommitSources {
        &self.sources
    }

    /// The same settings with another count per checkout; `None` unless it is
    /// one of the offered choices.
    #[must_use]
    pub fn with_per_checkout(&self, per_checkout: usize) -> Option<Self> {
        Self::new(per_checkout, self.total, self.sources.clone())
    }

    /// The same settings with another total; `None` unless it is one of the
    /// offered choices.
    #[must_use]
    pub fn with_total(&self, total: usize) -> Option<Self> {
        Self::new(self.per_checkout, total, self.sources.clone())
    }

    /// The same counts, read from every checkout: a project's page always
    /// shows all of its own repositories.
    #[must_use]
    pub fn with_all_sources(&self) -> Self {
        Self {
            sources: CommitSources::All,
            ..self.clone()
        }
    }

    /// The same settings with other sources.
    #[must_use]
    pub fn with_sources(&self, sources: CommitSources) -> Self {
        Self {
            sources,
            ..self.clone()
        }
    }

    /// Builds settings from stored text, replacing each missing or
    /// unoffered value with its default.
    #[must_use]
    pub fn from_stored(
        per_checkout: Option<&str>,
        total: Option<&str>,
        sources: Option<&str>,
    ) -> Self {
        let offered = |text: Option<&str>, choices: &[usize], default: usize| {
            text.and_then(|text| text.parse::<usize>().ok())
                .filter(|value| choices.contains(value))
                .unwrap_or(default)
        };
        Self {
            per_checkout: offered(
                per_checkout,
                &COMMITS_PER_CHECKOUT_CHOICES,
                DEFAULT_COMMITS_PER_CHECKOUT,
            ),
            total: offered(total, &RECENT_COMMITS_CHOICES, DEFAULT_RECENT_COMMITS),
            sources: sources.map_or(CommitSources::All, CommitSources::decode),
        }
    }
}

/// The checkouts commits will be read from, and how many readable ones the
/// settings left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ChosenSources {
    pub(super) included: Vec<(LocalCheckoutId, PathBuf)>,
    pub(super) excluded: usize,
}

/// Applies the person's choice to the readable checkouts, keeping their order.
pub(super) fn choose_sources(
    readable: Vec<(LocalCheckoutId, PathBuf)>,
    sources: &CommitSources,
) -> ChosenSources {
    let total = readable.len();
    let included: Vec<_> = readable
        .into_iter()
        .filter(|(id, _)| sources.includes(*id))
        .collect();
    ChosenSources {
        excluded: total - included.len(),
        included,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id() -> LocalCheckoutId {
        LocalCheckoutId::generate()
    }

    #[test]
    fn the_defaults_are_the_old_fixed_numbers_and_every_checkout() {
        let settings = RecentCommitSettings::default();
        assert_eq!((settings.per_checkout(), settings.total()), (3, 12));
        assert_eq!(settings.sources(), &CommitSources::All);
    }

    #[test]
    fn the_defaults_are_themselves_on_the_menus() {
        assert!(COMMITS_PER_CHECKOUT_CHOICES.contains(&DEFAULT_COMMITS_PER_CHECKOUT));
        assert!(RECENT_COMMITS_CHOICES.contains(&DEFAULT_RECENT_COMMITS));
    }

    #[test]
    fn only_offered_counts_can_be_built() {
        assert!(RecentCommitSettings::new(5, 20, CommitSources::All).is_some());
        assert!(RecentCommitSettings::new(4, 20, CommitSources::All).is_none());
        assert!(RecentCommitSettings::new(5, 21, CommitSources::All).is_none());
        assert!(RecentCommitSettings::new(0, 20, CommitSources::All).is_none());
        assert!(RecentCommitSettings::new(5, 1000, CommitSources::All).is_none());
    }

    #[test]
    fn stored_values_nobody_offers_fall_back_one_by_one() {
        let settings = RecentCommitSettings::from_stored(Some("10"), Some("7"), Some("all"));
        assert_eq!((settings.per_checkout(), settings.total()), (10, 12));
        let settings = RecentCommitSettings::from_stored(Some("many"), Some("30"), None);
        assert_eq!((settings.per_checkout(), settings.total()), (3, 30));
        let settings = RecentCommitSettings::from_stored(Some("-1"), Some(""), None);
        assert_eq!((settings.per_checkout(), settings.total()), (3, 12));
    }

    #[test]
    fn a_choice_of_checkouts_survives_being_stored() {
        let chosen: HashSet<_> = [id(), id(), id()].into_iter().collect();
        let sources = CommitSources::Chosen(chosen);
        assert_eq!(CommitSources::decode(&sources.encode()), sources);
        let none = CommitSources::Chosen(HashSet::new());
        assert_eq!(none.encode(), "chosen:");
        assert_eq!(CommitSources::decode("chosen:"), none);
        assert_eq!(CommitSources::decode("all"), CommitSources::All);
    }

    #[test]
    fn the_stored_text_does_not_depend_on_set_order() {
        // Twelve ids: an unsorted hash order would match by luck only once in
        // hundreds of millions of runs.
        let forward: HashSet<_> = (0..12).map(|_| id()).collect();
        let encoded = CommitSources::Chosen(forward).encode();
        let mut parts: Vec<_> = encoded
            .strip_prefix("chosen:")
            .unwrap()
            .split(',')
            .collect();
        let sorted = parts.clone();
        parts.sort_unstable();
        assert_eq!(parts, sorted);
    }

    #[test]
    fn damaged_stored_sources_mean_all_so_nothing_is_hidden() {
        let good = id();
        for text in [
            "",
            "everything",
            "chosen",
            "chosen:not-an-id",
            &format!("chosen:{good},oops"),
            &format!("chosen:{good},,"),
        ] {
            assert_eq!(CommitSources::decode(text), CommitSources::All, "{text:?}");
        }
    }

    #[test]
    fn a_chosen_set_includes_only_its_members_and_all_includes_everyone() {
        let (a, b) = (id(), id());
        let only_a = CommitSources::Chosen([a].into_iter().collect());
        assert!(only_a.includes(a));
        assert!(!only_a.includes(b));
        assert!(CommitSources::All.includes(b));
        assert!(!CommitSources::Chosen(HashSet::new()).includes(a));
    }

    #[test]
    fn choosing_keeps_the_order_and_counts_what_was_left_out() {
        let (a, b, c) = (id(), id(), id());
        let readable = vec![
            (a, PathBuf::from("/a")),
            (b, PathBuf::from("/b")),
            (c, PathBuf::from("/c")),
        ];
        let chosen = choose_sources(
            readable.clone(),
            &CommitSources::Chosen([c, a].into_iter().collect()),
        );
        assert_eq!(
            chosen.included,
            vec![readable[0].clone(), readable[2].clone()]
        );
        assert_eq!(chosen.excluded, 1);

        let all = choose_sources(readable.clone(), &CommitSources::All);
        assert_eq!((all.included, all.excluded), (readable.clone(), 0));

        let nothing = choose_sources(readable, &CommitSources::Chosen(HashSet::new()));
        assert_eq!((nothing.included.len(), nothing.excluded), (0, 3));
    }

    #[test]
    fn changing_one_count_keeps_the_other_and_the_sources() {
        let chosen = CommitSources::Chosen([id()].into_iter().collect());
        let settings = RecentCommitSettings::new(2, 8, chosen.clone()).unwrap();
        let more = settings.with_per_checkout(10).unwrap();
        assert_eq!((more.per_checkout(), more.total()), (10, 8));
        assert_eq!(more.sources(), &chosen);
        let fewer = settings.with_total(30).unwrap();
        assert_eq!((fewer.per_checkout(), fewer.total()), (2, 30));
        assert_eq!(fewer.sources(), &chosen);
        assert!(settings.with_per_checkout(4).is_none());
        assert!(settings.with_total(9).is_none());
    }

    #[test]
    fn a_project_page_keeps_the_counts_and_drops_the_choice() {
        let chosen = CommitSources::Chosen([id()].into_iter().collect());
        let settings = RecentCommitSettings::new(5, 20, chosen).unwrap();
        let project = settings.with_all_sources();
        assert_eq!((project.per_checkout(), project.total()), (5, 20));
        assert_eq!(project.sources(), &CommitSources::All);
    }
}
