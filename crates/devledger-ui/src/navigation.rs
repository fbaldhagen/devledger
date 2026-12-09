//! The primary navigation model (pure data; no widgets).

/// Top-level sections of the application, in sidebar order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    Overview,
    Projects,
    Repositories,
    GitExplorer,
    Journal,
    Decisions,
    Board,
    Settings,
}

impl Section {
    pub const ALL: [Self; 8] = [
        Self::Overview,
        Self::Projects,
        Self::Repositories,
        Self::GitExplorer,
        Self::Journal,
        Self::Decisions,
        Self::Board,
        Self::Settings,
    ];

    /// Stable identifier used for stack pages and action parameters.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Projects => "projects",
            Self::Repositories => "repositories",
            Self::GitExplorer => "git-explorer",
            Self::Journal => "journal",
            Self::Decisions => "decisions",
            Self::Board => "board",
            Self::Settings => "settings",
        }
    }

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Projects => "Projects",
            Self::Repositories => "Repositories",
            Self::GitExplorer => "Git Explorer",
            Self::Journal => "Journal",
            Self::Decisions => "Decisions",
            Self::Board => "Board",
            Self::Settings => "Settings",
        }
    }

    /// The small heading shown above this section in the sidebar when it
    /// starts a group of related sections. Overview stands alone at the top.
    #[must_use]
    pub const fn group_title(self) -> Option<&'static str> {
        match self {
            Self::Projects => Some("WORKSPACE"),
            Self::Journal => Some("ENGINEERING MEMORY"),
            _ => None,
        }
    }

    /// True when a rule is drawn above this section to set it apart.
    #[must_use]
    pub const fn is_set_apart(self) -> bool {
        matches!(self, Self::Settings)
    }

    /// Symbolic icon names in order of preference.
    ///
    /// Icon themes differ in which names they ship, so the UI uses the first
    /// candidate the active theme provides.
    #[must_use]
    pub const fn icon_candidates(self) -> &'static [&'static str] {
        match self {
            Self::Overview => &[
                "go-home-symbolic",
                "view-grid-symbolic",
                "user-home-symbolic",
            ],
            Self::Projects => &["folder-symbolic", "folder-documents-symbolic"],
            Self::Repositories => &["drive-harddisk-symbolic", "network-server-symbolic"],
            Self::GitExplorer => &["view-list-symbolic", "view-list-bullet-symbolic"],
            Self::Journal => &[
                "document-edit-symbolic",
                "text-editor-symbolic",
                "accessories-text-editor-symbolic",
                "emblem-documents-symbolic",
            ],
            Self::Decisions => &["emblem-important-symbolic", "dialog-information-symbolic"],
            Self::Board => &[
                "view-column-symbolic",
                "view-continuous-symbolic",
                "view-grid-symbolic",
                "view-list-symbolic",
            ],
            Self::Settings => &[
                "preferences-system-symbolic",
                "applications-system-symbolic",
                "emblem-system-symbolic",
                "preferences-other-symbolic",
            ],
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|section| section.id() == id)
    }

    #[must_use]
    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|section| *section == self)
            .unwrap_or(0)
    }

    /// Keyboard accelerator that jumps to this section (`Ctrl+1` ... `Ctrl+8`).
    #[must_use]
    pub fn accelerator(self) -> String {
        format!("<Control>{}", self.index() + 1)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn ids_are_unique_and_round_trip() {
        let ids: HashSet<_> = Section::ALL.iter().map(|s| s.id()).collect();
        assert_eq!(ids.len(), Section::ALL.len());
        for section in Section::ALL {
            assert_eq!(Section::from_id(section.id()), Some(section));
        }
        assert_eq!(Section::from_id("nope"), None);
    }

    #[test]
    fn accelerators_are_ctrl_1_to_8_in_order() {
        let accels: Vec<_> = Section::ALL.iter().map(|s| s.accelerator()).collect();
        assert_eq!(accels.first().map(String::as_str), Some("<Control>1"));
        assert_eq!(accels.last().map(String::as_str), Some("<Control>8"));
        assert_eq!(accels.iter().collect::<HashSet<_>>().len(), 8);
    }

    #[test]
    fn groups_start_where_expected_and_every_group_has_sections() {
        let starts: Vec<_> = Section::ALL
            .iter()
            .filter_map(|s| s.group_title().map(|title| (*s, title)))
            .collect();
        assert_eq!(
            starts,
            [
                (Section::Projects, "WORKSPACE"),
                (Section::Journal, "ENGINEERING MEMORY")
            ]
        );
        // The first section is never headed, and only Settings is set apart.
        assert!(Section::ALL[0].group_title().is_none());
        let apart: Vec<_> = Section::ALL.iter().filter(|s| s.is_set_apart()).collect();
        assert_eq!(apart, [&Section::Settings]);
    }

    #[test]
    fn every_section_offers_symbolic_icon_candidates() {
        for section in Section::ALL {
            let icons = section.icon_candidates();
            assert!(!icons.is_empty(), "{section:?} has no icons");
            assert!(icons.iter().all(|name| name.ends_with("-symbolic")));
        }
    }

    #[test]
    fn follows_the_documented_order() {
        let titles: Vec<_> = Section::ALL.iter().map(|s| s.title()).collect();
        assert_eq!(
            titles,
            [
                "Overview",
                "Projects",
                "Repositories",
                "Git Explorer",
                "Journal",
                "Decisions",
                "Board",
                "Settings"
            ]
        );
    }
}
