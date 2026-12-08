use gtk4 as gtk;

use crate::components::{first_available, status_page};
use crate::navigation::Section;

/// Page for sections whose features are not built yet.
pub fn placeholder(section: Section) -> gtk::Widget {
    let description = match section {
        Section::Overview => "Project activity and items that need attention will appear here.",
        Section::GitExplorer => "The commit graph, branches, tags and diffs will appear here.",
        Section::Journal => "Searchable engineering notes will appear here.",
        Section::Decisions => "Architectural decision records will appear here.",
        Section::Settings => {
            "Repository discovery, GitHub sign-in and synchronisation preferences will appear here."
        }
        Section::Projects | Section::Repositories | Section::Board => "",
    };
    status_page(
        first_available(section.icon_candidates()),
        section.title(),
        &format!("Coming soon. {description}"),
        None,
    )
    .into()
}
