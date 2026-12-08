use crate::decisions::DecisionService;
use crate::discovery::DiscoveryService;
use crate::export::ExportService;
use crate::fetch::FetchService;
use crate::github::GitHubAccountService;
use crate::history::HistoryService;
use crate::journal::JournalService;
use crate::kanban::KanbanService;
use crate::next_actions::NextActionService;
use crate::overview::OverviewService;
use crate::preferences::PreferencesService;
use crate::projects::ProjectService;
use crate::remote::RemoteInventoryService;
use crate::repositories::RepositoryService;
use crate::search::SearchService;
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
    pub journal: JournalService,
    pub decisions: DecisionService,
    pub next_actions: NextActionService,
    pub kanban: KanbanService,
    pub search: SearchService,
    pub overview: OverviewService,
    pub export: ExportService,
    pub fetch: FetchService,
    pub github: GitHubAccountService,
    pub remote: RemoteInventoryService,
    pub preferences: PreferencesService,
}
