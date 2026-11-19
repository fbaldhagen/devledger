use crate::discovery::DiscoveryService;
use crate::github::GitHubAccountService;
use crate::history::HistoryService;
use crate::preferences::PreferencesService;
use crate::projects::ProjectService;
use crate::repositories::RepositoryService;
use crate::status::StatusService;

/// The set of use-case services handed to the presentation layer.
///
/// Built once by the composition root; cloning is cheap (shared `Arc`s).
#[derive(Debug, Clone)]
pub struct AppServices {
    pub projects: ProjectService,
    pub repositories: RepositoryService,
    pub discovery: DiscoveryService,
    pub status: StatusService,
    pub history: HistoryService,
    pub github: GitHubAccountService,
    pub preferences: PreferencesService,
}
