//! The content views behind each navigation section.

mod backup_section;
mod board;
mod commit_menu;
mod decisions;
mod github_section;
mod journal;
mod landing;
mod next_actions;
mod overview;
mod project_overview;
mod projects;
mod repositories;
mod settings;

pub use board::BoardView;
pub use decisions::DecisionsView;
pub use journal::JournalView;
pub use landing::LandingPage;
use next_actions::{NextActionsPanel, PanelContext, compact};
pub use overview::OverviewView;
use project_overview::ProjectOverviewPanel;
pub use project_overview::{Create, CreateFn};
pub use projects::ProjectsView;
pub use repositories::RepositoriesView;
pub use settings::SettingsView;

use devledger_domain::repositories::{Provider, Repository};
use gtk4 as gtk;
use gtk4::prelude::*;

/// Human-readable provider name.
fn provider_label(provider: Provider) -> &'static str {
    match provider {
        Provider::GitHub => "GitHub",
    }
}

/// "Local only" or "GitHub · owner", for list subtitles.
fn remote_summary(repository: &Repository) -> String {
    match &repository.remote {
        None => "Local only".to_owned(),
        Some(remote) => format!("{} · {}", provider_label(remote.provider), remote.owner),
    }
}

/// The window containing `widget`, for parenting dialogs.
fn parent_window(widget: &impl IsA<gtk::Widget>) -> Option<gtk::Window> {
    widget.root().and_downcast::<gtk::Window>()
}

/// A section heading label.
fn heading(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .hexpand(true)
        .css_classes(["dl-section-title"])
        .build()
}

/// Removes every child of `list`.
fn clear_list(list: &gtk::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}
