use std::cell::RefCell;
use std::rc::Rc;

use devledger_application::AppServices;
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
use crate::views::{
    DecisionsView, JournalView, ProjectsView, RepositoriesView, SettingsView, placeholder,
};

const DEFAULT_WINDOW_SIZE: (i32, i32) = (1400, 820);
const SIDEBAR_WIDTH: i32 = 210;
const START_SECTION: Section = Section::Projects;

/// Builds the main window: navigation sidebar, banner and section pages.
pub fn build(
    app: &gtk::Application,
    runner: &BackgroundRunner,
    services: &AppServices,
) -> gtk::ApplicationWindow {
    let banner = Banner::new();
    let ctx = UiContext::new(runner.clone(), services.clone(), banner.clone());

    let projects = ProjectsView::new(&ctx);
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
    let repositories = RepositoriesView::new(&ctx, &scan, &remote_refresh, open_in_explorer);
    let settings = SettingsView::new(&ctx, &scan, &remote_refresh);
    let journal = JournalView::new(&ctx);
    let decisions = DecisionsView::new(&ctx);

    let pages = gtk::Stack::builder().hexpand(true).vexpand(true).build();
    for section in Section::ALL {
        let page: gtk::Widget = match section {
            Section::Projects => projects.widget().clone().upcast(),
            Section::Repositories => repositories.widget().clone().upcast(),
            Section::Settings => settings.widget().clone().upcast(),
            Section::Journal => journal.widget().clone().upcast(),
            Section::Decisions => decisions.widget().clone().upcast(),
            Section::GitExplorer => explorer.widget().clone().upcast(),
            Section::Overview => placeholder(Section::Overview),
        };
        pages.add_named(&page, Some(section.id()));
    }

    // Single path for showing a section, used by the sidebar, shortcuts and refresh.
    let enter_section: Rc<dyn Fn(Section, bool)> = Rc::new({
        let pages = pages.clone();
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
                Section::Overview => {}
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
    let sidebar_scroller = gtk::ScrolledWindow::builder()
        .child(&sidebar)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();

    let main = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    main.append(banner.widget());
    main.append(&pages);

    let layout = gtk::Paned::builder()
        .orientation(gtk::Orientation::Horizontal)
        .start_child(&sidebar_scroller)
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
    register_actions(app, &window, &sidebar, &enter_section);
    select_section(&sidebar, START_SECTION);
    scan_on_launch_if_enabled(&ctx, &scan);
    schedule_remote_refresh(&ctx, &remote_refresh);
    window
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

    window.add_action_entries([goto, refresh]);

    for section in Section::ALL {
        app.set_accels_for_action(
            &format!("win.goto('{}')", section.id()),
            &[section.accelerator().as_str()],
        );
    }
    app.set_accels_for_action("win.refresh", &["F5", "<Control>r"]);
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
