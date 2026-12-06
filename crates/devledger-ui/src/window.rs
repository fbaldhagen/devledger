use std::cell::RefCell;
use std::rc::Rc;

use devledger_application::AppServices;
use devledger_application::ports::SearchTarget;
use devledger_domain::journal::{EntryInput, JournalEntryId};
use devledger_domain::repositories::LocalCheckoutId;
use gtk4 as gtk;
use gtk4::prelude::*;
use gtk4::{gio, glib};

use crate::bridge::BackgroundRunner;
use crate::components::{Banner, first_available};
use crate::context::UiContext;
use crate::explorer::ExplorerView;
use crate::navigation::Section;
use crate::remote::RemoteRefreshController;
use crate::scan::ScanController;
use crate::search_palette;
use crate::views::{
    DecisionsView, JournalView, OverviewView, ProjectsView, RepositoriesView, SettingsView,
};

const DEFAULT_WINDOW_SIZE: (i32, i32) = (1400, 820);
const SIDEBAR_WIDTH: i32 = 210;
const START_SECTION: Section = Section::Overview;

/// Builds the main window: navigation sidebar, banner and section pages.
#[allow(clippy::too_many_lines)] // the one place that creates and wires every view
pub fn build(
    app: &gtk::Application,
    runner: &BackgroundRunner,
    services: &AppServices,
) -> gtk::ApplicationWindow {
    let banner = Banner::new();
    let ctx = UiContext::new(runner.clone(), services.clone(), banner.clone());

    let projects = Rc::new(ProjectsView::new(&ctx));
    let scan = ScanController::new(ctx.clone());
    let remote_refresh = RemoteRefreshController::new(ctx.clone());
    let explorer = Rc::new(ExplorerView::new(&ctx));
    // Filled in once the sidebar exists; lets other views jump to a section.
    let sidebar_slot: Rc<RefCell<Option<gtk::ListBox>>> = Rc::new(RefCell::new(None));
    let open_in_explorer: Rc<dyn Fn(LocalCheckoutId)> = Rc::new({
        let (explorer, sidebar_slot) = (Rc::clone(&explorer), Rc::clone(&sidebar_slot));
        move |id| {
            explorer.prefer_checkout(id);
            if let Some(sidebar) = sidebar_slot.borrow().as_ref() {
                select_section(sidebar, Section::GitExplorer);
            }
        }
    });
    let repositories = Rc::new(RepositoriesView::new(
        &ctx,
        &scan,
        &remote_refresh,
        Rc::clone(&open_in_explorer),
    ));
    let overview = Rc::new(OverviewView::new(&ctx));
    let settings = SettingsView::new(&ctx, &scan, &remote_refresh);
    let journal = Rc::new(JournalView::new(&ctx));
    let decisions = Rc::new(DecisionsView::new(&ctx));

    let pages = gtk::Stack::builder().hexpand(true).vexpand(true).build();
    for section in Section::ALL {
        let page: gtk::Widget = match section {
            Section::Projects => projects.widget().clone().upcast(),
            Section::Repositories => repositories.widget().clone().upcast(),
            Section::Settings => settings.widget().clone().upcast(),
            Section::Journal => journal.widget().clone().upcast(),
            Section::Decisions => decisions.widget().clone().upcast(),
            Section::GitExplorer => explorer.widget().clone().upcast(),
            Section::Overview => overview.widget().clone().upcast(),
        };
        pages.add_named(&page, Some(section.id()));
    }

    // Single path for showing a section, used by the sidebar, shortcuts and refresh.
    let enter_section: Rc<dyn Fn(Section, bool)> = Rc::new({
        let pages = pages.clone();
        let (projects, repositories) = (Rc::clone(&projects), Rc::clone(&repositories));
        let (journal, decisions) = (Rc::clone(&journal), Rc::clone(&decisions));
        let (explorer, overview) = (Rc::clone(&explorer), Rc::clone(&overview));
        move |section, force| {
            pages.set_visible_child_name(section.id());
            // Data is refreshed every time a section is entered.
            match section {
                Section::Projects => projects.reload(),
                Section::Repositories => repositories.reload(),
                Section::Settings => settings.reload(),
                Section::Journal => journal.reload(),
                Section::Decisions => decisions.reload(),
                // Re-reading a repository is heavier, so only on request.
                Section::GitExplorer if force => explorer.refresh(),
                Section::GitExplorer => explorer.reload(),
                // Live readings are taken each time the page is shown.
                Section::Overview => overview.reload(),
            }
        }
    });

    let sidebar = build_sidebar();
    sidebar.connect_row_selected({
        let enter_section = Rc::clone(&enter_section);
        move |_, row| {
            if let Some(section) = row.and_then(section_of_row) {
                enter_section(section, false);
            }
        }
    });
    let side = side_panel(&sidebar);

    let main = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    main.append(banner.widget());
    main.append(&pages);

    let layout = gtk::Paned::builder()
        .orientation(gtk::Orientation::Horizontal)
        .start_child(&side)
        .end_child(&main)
        .position(SIDEBAR_WIDTH)
        .resize_start_child(false)
        .shrink_start_child(false)
        .shrink_end_child(false)
        .build();

    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("DevLedger")
        .default_width(DEFAULT_WINDOW_SIZE.0)
        .default_height(DEFAULT_WINDOW_SIZE.1)
        .child(&layout)
        .build();

    *sidebar_slot.borrow_mut() = Some(sidebar.clone());
    let navigate = search_navigation(
        &sidebar_slot,
        &projects,
        &repositories,
        &journal,
        &decisions,
        ctx.banner(),
    );
    journal.connect_navigate(Rc::clone(&navigate));
    projects.connect_overview(Rc::clone(&navigate), Rc::clone(&open_in_explorer));
    overview.connect(Rc::clone(&navigate), open_in_explorer);
    explorer.connect_notes(
        Rc::clone(&navigate_to_entry(&navigate)),
        new_note_from_explorer(&sidebar_slot, &journal, ctx.banner()),
    );
    register_actions(app, &window, &sidebar, &enter_section, &ctx, &navigate);
    select_section(&sidebar, START_SECTION);
    scan_on_launch_if_enabled(&ctx, &scan);
    schedule_remote_refresh(&ctx, &remote_refresh);
    window
}

/// Where a search result goes: show its section and select the item.
fn search_navigation(
    sidebar_slot: &Rc<RefCell<Option<gtk::ListBox>>>,
    projects: &Rc<ProjectsView>,
    repositories: &Rc<RepositoriesView>,
    journal: &Rc<JournalView>,
    decisions: &Rc<DecisionsView>,
    banner: &Banner,
) -> Rc<dyn Fn(SearchTarget)> {
    let sidebar_slot = Rc::clone(sidebar_slot);
    let (projects, repositories) = (Rc::clone(projects), Rc::clone(repositories));
    let (journal, decisions) = (Rc::clone(journal), Rc::clone(decisions));
    let banner = banner.clone();
    Rc::new(move |target| {
        let section = match target {
            SearchTarget::Project(id) => {
                projects.focus(id);
                Section::Projects
            }
            SearchTarget::Repository(id) => {
                repositories.focus(id);
                Section::Repositories
            }
            SearchTarget::JournalEntry(id) => {
                if !journal.focus(id) {
                    banner.show_info("Finish or cancel the entry you are editing, then try again.");
                }
                Section::Journal
            }
            SearchTarget::Decision(id) => {
                if !decisions.focus(id) {
                    banner.show_info(
                        "Finish or cancel the decision you are editing, then try again.",
                    );
                }
                Section::Decisions
            }
        };
        if let Some(sidebar) = sidebar_slot.borrow().as_ref() {
            select_section(sidebar, section);
        }
    })
}

/// Opening a journal entry from a link is the same as opening it from a
/// search result.
fn navigate_to_entry(navigate: &Rc<dyn Fn(SearchTarget)>) -> Rc<dyn Fn(JournalEntryId)> {
    let navigate = Rc::clone(navigate);
    Rc::new(move |id| navigate(SearchTarget::JournalEntry(id)))
}

/// Writing a note about a commit: the journal opens its editor with the
/// commit filled in, and the Journal section is shown. Refused, with a
/// banner, while another entry is being edited.
fn new_note_from_explorer(
    sidebar_slot: &Rc<RefCell<Option<gtk::ListBox>>>,
    journal: &Rc<JournalView>,
    banner: &Banner,
) -> Rc<dyn Fn(EntryInput)> {
    let sidebar_slot = Rc::clone(sidebar_slot);
    let journal = Rc::clone(journal);
    let banner = banner.clone();
    Rc::new(move |input| {
        if !journal.start_note(input) {
            banner.show_info("Finish or cancel the entry you are editing, then try again.");
            return;
        }
        if let Some(sidebar) = sidebar_slot.borrow().as_ref() {
            select_section(sidebar, Section::Journal);
        }
    })
}

/// The left column: the search button above the section list.
fn side_panel(sidebar: &gtk::ListBox) -> gtk::Box {
    let scroller = gtk::ScrolledWindow::builder()
        .child(sidebar)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    let search_button = gtk::Button::builder()
        .label("Search…")
        .action_name("win.search")
        .tooltip_text("Search everything (Ctrl+K)")
        .css_classes(["flat"])
        .margin_top(6)
        .margin_start(6)
        .margin_end(6)
        .build();
    let side = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    side.append(&search_button);
    side.append(&scroller);
    side
}

fn build_sidebar() -> gtk::ListBox {
    let sidebar = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["navigation-sidebar"])
        .build();

    for section in Section::ALL {
        let row = gtk::Box::builder()
            .spacing(10)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(8)
            .margin_end(8)
            .tooltip_text(format!("{} ({})", section.title(), shortcut_hint(section)))
            .build();
        row.append(&gtk::Image::from_icon_name(first_available(
            section.icon_candidates(),
        )));
        row.append(
            &gtk::Label::builder()
                .label(section.title())
                .xalign(0.0)
                .build(),
        );
        sidebar.append(&row);
    }
    sidebar
}

/// "Ctrl+2" for display in tooltips.
fn shortcut_hint(section: Section) -> String {
    format!("Ctrl+{}", section.index() + 1)
}

fn section_of_row(row: &gtk::ListBoxRow) -> Option<Section> {
    Section::ALL
        .get(usize::try_from(row.index()).ok()?)
        .copied()
}

fn select_section(sidebar: &gtk::ListBox, section: Section) {
    let index = i32::try_from(section.index()).unwrap_or(0);
    sidebar.select_row(sidebar.row_at_index(index).as_ref());
}

fn register_actions(
    app: &gtk::Application,
    window: &gtk::ApplicationWindow,
    sidebar: &gtk::ListBox,
    enter_section: &Rc<dyn Fn(Section, bool)>,
    ctx: &UiContext,
    navigate: &Rc<dyn Fn(SearchTarget)>,
) {
    let goto = gio::ActionEntry::<gtk::ApplicationWindow>::builder("goto")
        .parameter_type(Some(glib::VariantTy::STRING))
        .activate({
            let sidebar = sidebar.clone();
            move |_, _, parameter| {
                if let Some(section) = parameter
                    .and_then(|value| value.str())
                    .and_then(Section::from_id)
                {
                    select_section(&sidebar, section);
                }
            }
        })
        .build();

    let refresh = gio::ActionEntry::<gtk::ApplicationWindow>::builder("refresh")
        .activate({
            let sidebar = sidebar.clone();
            let enter_section = Rc::clone(enter_section);
            move |_, _, _| {
                if let Some(section) = sidebar.selected_row().as_ref().and_then(section_of_row) {
                    enter_section(section, true);
                }
            }
        })
        .build();

    let search = gio::ActionEntry::<gtk::ApplicationWindow>::builder("search")
        .activate({
            let ctx = ctx.clone();
            let navigate = Rc::clone(navigate);
            move |window, _, _| {
                search_palette::open(window.upcast_ref(), &ctx, Rc::clone(&navigate));
            }
        })
        .build();

    window.add_action_entries([goto, refresh, search]);

    for section in Section::ALL {
        app.set_accels_for_action(
            &format!("win.goto('{}')", section.id()),
            &[section.accelerator().as_str()],
        );
    }
    app.set_accels_for_action("win.refresh", &["F5", "<Control>r"]);
    app.set_accels_for_action("win.search", &["<Control>k", "<Control>f"]);
}

/// Starts a scan at launch only when the user has turned that on.
fn scan_on_launch_if_enabled(ctx: &UiContext, scan: &ScanController) {
    let scan = scan.clone();
    ctx.call(
        |services| services.preferences.load(),
        move |result| match result {
            Ok(preferences) if preferences.scan_on_launch => scan.start(),
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "could not read preferences"),
        },
    );
}

/// Applies the person's chosen automatic refresh interval (off by default).
/// Nothing is requested from GitHub until the first interval has elapsed.
fn schedule_remote_refresh(ctx: &UiContext, refresh: &RemoteRefreshController) {
    let refresh = refresh.clone();
    ctx.call(
        |services| services.preferences.load(),
        move |result| match result {
            Ok(preferences) => refresh.set_interval_minutes(preferences.github_refresh_minutes),
            Err(error) => tracing::warn!(%error, "could not read preferences"),
        },
    );
}
