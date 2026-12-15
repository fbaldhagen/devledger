use std::cell::{Cell, RefCell};
use std::rc::Rc;

use devledger_application::ApplicationResult;
use devledger_application::ports::{ActionScope, ArchiveFilter};
use devledger_application::projects::LinkedRepository;
use devledger_domain::next_actions::NextActionInput;
use devledger_domain::projects::{Project, ProjectId};
use devledger_domain::repositories::Repository;
use gtk4 as gtk;
use gtk4::prelude::*;

use super::overview::{Navigate, OpenCheckout};
use super::{
    Create, CreateFn, NextActionsPanel, PanelContext, ProjectOverviewPanel, clear_list,
    parent_window, remote_summary,
};
use crate::components::Card;
use crate::components::{
    FieldSpec, FormSpec, MasterList, MasterListConfig, RowContent, present_form, status_page,
};
use crate::context::UiContext;
use crate::errors::user_message;
use crate::format;

/// Opens a project's Kanban board.
type OpenBoard = Rc<dyn Fn(ProjectId)>;

const NO_SELECTION: &str = "none";
const DETAIL: &str = "detail";

/// A project and the repositories linked to it.
struct ProjectDetail {
    project: Project,
    repositories: Vec<LinkedRepository>,
}

/// The "Projects" section: project list on the left, details on the right.
pub struct ProjectsView {
    paned: gtk::Paned,
    inner: Rc<Inner>,
}

struct Inner {
    ctx: UiContext,
    anchor: gtk::Paned,
    list: Rc<MasterList<Project>>,
    pane: DetailPane,
    show_archived: Cell<bool>,
    archived_toggle: gtk::ToggleButton,
    /// A search result asked for `selected`; if it is not in the list it may
    /// be archived, so the archived projects are shown once and tried again.
    focusing: Cell<bool>,
    selected: Cell<Option<ProjectId>>,
    /// Opens a project's Kanban board (the window supplies it).
    open_board: RefCell<Option<OpenBoard>>,
    current: RefCell<Option<ProjectDetail>>,
    list_generation: Cell<u64>,
    detail_generation: Cell<u64>,
}

impl ProjectsView {
    pub fn new(ctx: &UiContext) -> Self {
        let list = MasterList::new(MasterListConfig {
            row: project_row,
            search_text: project_search_text,
            search_placeholder: "Search projects",
            empty_icon: "folder-symbolic",
            empty_title: "No projects yet",
            empty_description: "Create a project to group related repositories, notes and decisions.",
        });
        let pane = DetailPane::new(ctx);

        let paned = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .start_child(list.widget())
            .end_child(&pane.root)
            .position(320)
            .resize_start_child(false)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .build();

        let inner = Rc::new(Inner {
            ctx: ctx.clone(),
            anchor: paned.clone(),
            list,
            pane,
            show_archived: Cell::new(false),
            archived_toggle: gtk::ToggleButton::builder()
                .label("Archived")
                .tooltip_text("Show archived projects")
                .build(),
            focusing: Cell::new(false),
            selected: Cell::new(None),
            open_board: RefCell::new(None),
            current: RefCell::new(None),
            list_generation: Cell::new(0),
            detail_generation: Cell::new(0),
        });
        Inner::wire(&inner);
        Self { paned, inner }
    }

    pub fn widget(&self) -> &gtk::Paned {
        &self.paned
    }

    /// Loads fresh data from the database.
    /// Lets the project overview open notes, decisions and checkouts.
    pub fn connect_overview(&self, navigate: Navigate, open_checkout: OpenCheckout) {
        self.inner.pane.overview.connect(navigate, open_checkout);
    }

    /// Lets the cards on the project page start things. *Link Repository* is
    /// the project page's own flow; a note or a decision goes to `start`,
    /// which the window supplies.
    pub fn connect_create(&self, start: CreateFn) {
        let inner = Rc::clone(&self.inner);
        self.inner
            .pane
            .overview
            .connect_create(Rc::new(move |project, what| match what {
                Create::LinkRepository => {
                    // Only for the project whose page this is.
                    let shown = inner
                        .current
                        .borrow()
                        .as_ref()
                        .is_some_and(|d| d.project.id == project);
                    if shown {
                        inner.link_repository();
                    }
                }
                Create::Note | Create::Decision => start(project, what),
            }));
    }

    /// Lets the project detail open the project's board.
    pub fn connect_open_board(&self, open: OpenBoard) {
        *self.inner.open_board.borrow_mut() = Some(open);
    }

    pub fn reload(&self) {
        self.inner.reload();
    }

    /// Selects `id`, clearing the search, showing archived projects if that
    /// is where it turns out to be, and scrolling it into view.
    pub fn focus(&self, id: ProjectId) {
        self.inner.focus(id);
    }
}

fn project_row(project: &Project) -> RowContent {
    let subtitle = if project.is_archived() {
        "Archived".to_owned()
    } else {
        project
            .description
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned()
    };
    RowContent {
        title: project.name.to_string(),
        subtitle,
        dimmed: project.is_archived(),
    }
}

fn project_search_text(project: &Project) -> String {
    format!("{} {}", project.name, project.description).to_lowercase()
}

impl Inner {
    fn wire(this: &Rc<Self>) {
        this.list.connect_retry({
            let this = Rc::clone(this);
            move || this.reload()
        });
        this.list.connect_selection_changed({
            let this = Rc::clone(this);
            move |project| this.on_selection(project.map(|p| p.id))
        });

        let archived = this.archived_toggle.clone();
        archived.connect_toggled({
            let this = Rc::clone(this);
            move |button| {
                this.show_archived.set(button.is_active());
                this.reload();
            }
        });
        let new_button = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text("New project")
            .css_classes(["suggested-action"])
            .build();
        new_button.update_property(&[gtk::accessible::Property::Label("New project")]);
        new_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.new_project()
        });
        this.list.toolbar().append(&archived);
        this.list.toolbar().append(&new_button);

        this.pane.edit_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.edit_project()
        });
        this.pane.archive_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.toggle_archive()
        });
        this.pane.link_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.link_repository()
        });
        this.pane.board_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| {
                let open = this.open_board.borrow().clone();
                if let (Some(open), Some(id)) = (open, this.selected.get()) {
                    open(id);
                }
            }
        });
    }

    // ---------- loading ----------

    fn focus(self: &Rc<Self>, id: ProjectId) {
        self.list.clear_search();
        self.list.reveal_selection_on_next_load();
        self.selected.set(Some(id));
        self.focusing.set(true);
        self.reload();
    }

    fn reload(self: &Rc<Self>) {
        let generation = self.list_generation.get() + 1;
        self.list_generation.set(generation);
        self.list.show_loading_if_first_load();

        let filter = if self.show_archived.get() {
            ArchiveFilter::IncludeArchived
        } else {
            ArchiveFilter::ActiveOnly
        };
        let this = Rc::clone(self);
        self.ctx.call(
            move |services| services.projects.list_projects(filter),
            move |result| {
                if this.list_generation.get() != generation {
                    return; // a newer reload superseded this one
                }
                match result {
                    Ok(projects) => this.apply_projects(projects),
                    Err(error) => this.list.show_error(&user_message(&error)),
                }
            },
        );
    }

    fn apply_projects(self: &Rc<Self>, projects: Vec<Project>) {
        let wanted = self.selected.get();
        let reselected = self.list.set_items(projects, |p| Some(p.id) == wanted);
        if self.focusing.replace(false)
            && !reselected
            && wanted.is_some()
            && !self.show_archived.get()
        {
            // Turning the toggle on reloads with archived projects included.
            self.archived_toggle.set_active(true);
            return;
        }
        match (reselected, wanted) {
            (true, Some(id)) => self.load_detail(id),
            _ => self.clear_selection(),
        }
    }

    fn on_selection(self: &Rc<Self>, id: Option<ProjectId>) {
        self.selected.set(id);
        match id {
            Some(id) => self.load_detail(id),
            None => self.clear_selection(),
        }
    }

    fn clear_selection(&self) {
        self.selected.set(None);
        self.current.borrow_mut().take();
        self.detail_generation.set(self.detail_generation.get() + 1);
        self.pane.overview.clear();
        self.pane.root.set_visible_child_name(NO_SELECTION);
    }

    fn load_detail(self: &Rc<Self>, id: ProjectId) {
        let generation = self.detail_generation.get() + 1;
        self.detail_generation.set(generation);

        let this = Rc::clone(self);
        self.ctx.call(
            move |services| -> ApplicationResult<ProjectDetail> {
                Ok(ProjectDetail {
                    project: services.projects.get_project(id)?,
                    repositories: services.projects.project_repositories(id)?,
                })
            },
            move |result| {
                if this.detail_generation.get() != generation {
                    return;
                }
                match result {
                    Ok(detail) => this.show_detail(detail),
                    Err(error) => this.ctx.banner().show_error(&user_message(&error)),
                }
            },
        );
    }

    fn show_detail(self: &Rc<Self>, detail: ProjectDetail) {
        let project = &detail.project;
        let pane = &self.pane;

        pane.title.set_text(project.name.as_str());
        pane.badge.set_visible(project.is_archived());
        if project.description.is_empty() {
            pane.description.set_text("No description.");
            pane.description.add_css_class("dim-label");
        } else {
            pane.description.set_text(&project.description);
            pane.description.remove_css_class("dim-label");
        }
        pane.meta.set_text(&format!(
            "Created {} · Updated {}",
            format::timestamp(project.created_at),
            format::timestamp(project.updated_at)
        ));
        // A board is for a project that is in use.
        pane.board_button.set_sensitive(!project.is_archived());
        pane.archive_button.set_label(if project.is_archived() {
            "Restore"
        } else {
            "Archive"
        });

        clear_list(&pane.links);
        for linked in &detail.repositories {
            pane.links.append(&self.link_row(project, linked));
        }
        let has_links = !detail.repositories.is_empty();
        pane.links_frame.set_visible(has_links);
        pane.no_links.set_visible(!has_links);

        pane.overview.show(project.id);
        pane.actions.show(PanelContext {
            scope: ActionScope::Project(project.id),
            links: NextActionInput {
                project: Some(project.id),
                ..NextActionInput::default()
            },
        });

        *self.current.borrow_mut() = Some(detail);
        pane.root.set_visible_child_name(DETAIL);
    }

    fn link_row(self: &Rc<Self>, project: &Project, linked: &LinkedRepository) -> gtk::Box {
        let repository = &linked.repository;
        let is_primary = project.primary_repository == Some(repository.id);
        let project_id = project.id;
        let repository_id = repository.id;

        let title = if is_primary {
            format!("{} (primary)", repository.name)
        } else {
            repository.name.to_string()
        };
        let mut details = vec![remote_summary(repository)];
        if let Some(role) = &linked.link.role {
            details.insert(0, role.clone());
        }

        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        text.append(&gtk::Label::builder().label(title).xalign(0.0).build());
        text.append(
            &gtk::Label::builder()
                .label(details.join(" · "))
                .xalign(0.0)
                .css_classes(["dim-label", "caption"])
                .build(),
        );

        let primary_button = gtk::Button::builder()
            .label(if is_primary {
                "Clear Primary"
            } else {
                "Make Primary"
            })
            .valign(gtk::Align::Center)
            .build();
        primary_button.connect_clicked({
            let this = Rc::clone(self);
            move |_| {
                let primary = (!is_primary).then_some(repository_id);
                this.mutate(project_id, move |services| {
                    services
                        .projects
                        .set_primary_repository(project_id, primary)
                        .map(|_| ())
                });
            }
        });
        let unlink_button = gtk::Button::builder()
            .label("Unlink")
            .valign(gtk::Align::Center)
            .build();
        unlink_button.connect_clicked({
            let this = Rc::clone(self);
            move |_| {
                this.mutate(project_id, move |services| {
                    services
                        .projects
                        .unlink_repository(project_id, repository_id)
                });
            }
        });

        let row = gtk::Box::builder()
            .spacing(8)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(10)
            .margin_end(10)
            .build();
        row.append(&text);
        row.append(&primary_button);
        row.append(&unlink_button);
        row
    }

    // ---------- actions ----------

    /// Runs a change, then refreshes the detail pane; failures go to the banner.
    fn mutate(
        self: &Rc<Self>,
        project: ProjectId,
        work: impl FnOnce(&devledger_application::AppServices) -> ApplicationResult<()> + Send + 'static,
    ) {
        let this = Rc::clone(self);
        self.ctx.call(work, move |result| match result {
            Ok(()) => this.load_detail(project),
            Err(error) => this.ctx.banner().show_error(&user_message(&error)),
        });
    }

    fn new_project(self: &Rc<Self>) {
        let spec = FormSpec {
            title: "New Project",
            submit_label: "Create",
            fields: vec![
                FieldSpec::single_line("Name", ""),
                FieldSpec::multi_line("Description", ""),
            ],
        };
        let this = Rc::clone(self);
        present_form(
            parent_window(&self.anchor).as_ref(),
            &spec,
            move |values, completion| {
                let this = Rc::clone(&this);
                this.ctx.clone().call(
                    move |services| services.projects.create_project(&values[0], &values[1]),
                    move |result| match result {
                        Ok(project) => {
                            completion.success();
                            this.selected.set(Some(project.id));
                            this.reload();
                        }
                        Err(error) => completion.failure(&user_message(&error)),
                    },
                );
            },
        );
    }

    fn edit_project(self: &Rc<Self>) {
        let Some((id, name, description)) = self.current.borrow().as_ref().map(|d| {
            (
                d.project.id,
                d.project.name.to_string(),
                d.project.description.clone(),
            )
        }) else {
            return;
        };
        let spec = FormSpec {
            title: "Edit Project",
            submit_label: "Save",
            fields: vec![
                FieldSpec::single_line("Name", name),
                FieldSpec::multi_line("Description", description),
            ],
        };
        let this = Rc::clone(self);
        present_form(
            parent_window(&self.anchor).as_ref(),
            &spec,
            move |values, completion| {
                let this = Rc::clone(&this);
                this.ctx.clone().call(
                    move |services| services.projects.update_project(id, &values[0], &values[1]),
                    move |result| match result {
                        Ok(_) => {
                            completion.success();
                            this.reload();
                        }
                        Err(error) => completion.failure(&user_message(&error)),
                    },
                );
            },
        );
    }

    fn toggle_archive(self: &Rc<Self>) {
        let Some((id, archived)) = self
            .current
            .borrow()
            .as_ref()
            .map(|d| (d.project.id, d.project.is_archived()))
        else {
            return;
        };
        let this = Rc::clone(self);
        self.ctx.call(
            move |services| {
                if archived {
                    services.projects.unarchive_project(id)
                } else {
                    services.projects.archive_project(id)
                }
            },
            move |result| match result {
                Ok(_) => this.reload(),
                Err(error) => this.ctx.banner().show_error(&user_message(&error)),
            },
        );
    }

    fn link_repository(self: &Rc<Self>) {
        let Some((project_id, linked_ids)) = self.current.borrow().as_ref().map(|d| {
            let ids: Vec<_> = d.repositories.iter().map(|l| l.repository.id).collect();
            (d.project.id, ids)
        }) else {
            return;
        };

        let this = Rc::clone(self);
        self.ctx.call(
            move |services| {
                services.repositories.list_repositories().map(|all| {
                    all.into_iter().filter(|r| !linked_ids.contains(&r.id)).collect::<Vec<_>>()
                })
            },
            move |result| match result {
                Ok(candidates) if candidates.is_empty() => this.ctx.banner().show_info(
                    "There are no other repositories to link. Add one in the Repositories section first.",
                ),
                Ok(candidates) => this.present_link_dialog(project_id, candidates),
                Err(error) => this.ctx.banner().show_error(&user_message(&error)),
            },
        );
    }

    fn present_link_dialog(self: &Rc<Self>, project_id: ProjectId, candidates: Vec<Repository>) {
        let labels = candidates
            .iter()
            .map(|r| format!("{} ({})", r.name, remote_summary(r)))
            .collect();
        let spec = FormSpec {
            title: "Link Repository",
            submit_label: "Link",
            fields: vec![
                FieldSpec::choice("Repository", labels),
                FieldSpec::single_line("Role (optional, e.g. frontend)", ""),
            ],
        };
        let candidates = Rc::new(candidates);
        let this = Rc::clone(self);
        present_form(
            parent_window(&self.anchor).as_ref(),
            &spec,
            move |values, completion| {
                let Some(repository) = values[0]
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| candidates.get(index))
                else {
                    completion.failure("Choose a repository.");
                    return;
                };
                let repository_id = repository.id;
                let this = Rc::clone(&this);
                this.ctx.clone().call(
                    move |services| {
                        let role = Some(values[1].as_str());
                        services
                            .projects
                            .link_repository(project_id, repository_id, role)
                    },
                    move |result| match result {
                        Ok(_) => {
                            completion.success();
                            this.load_detail(project_id);
                        }
                        Err(error) => completion.failure(&user_message(&error)),
                    },
                );
            },
        );
    }
}

/// Widgets of the right-hand detail pane.
struct DetailPane {
    root: gtk::Stack,
    title: gtk::Label,
    badge: gtk::Label,
    description: gtk::Label,
    meta: gtk::Label,
    edit_button: gtk::Button,
    archive_button: gtk::Button,
    board_button: gtk::Button,
    link_button: gtk::Button,
    links: gtk::ListBox,
    links_frame: gtk::Frame,
    no_links: gtk::Label,
    overview: ProjectOverviewPanel,
    actions: NextActionsPanel,
}

impl DetailPane {
    #[allow(clippy::too_many_lines)] // one place that builds the whole pane
    fn new(ctx: &UiContext) -> Self {
        let title = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .selectable(true)
            .css_classes(["dl-detail-title"])
            .build();
        let badge = gtk::Label::builder()
            .label("Archived")
            .valign(gtk::Align::Center)
            .css_classes(["dl-chip", "sev-attention"])
            .visible(false)
            .build();
        let description = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .selectable(true)
            .build();
        let meta = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["dl-meta"])
            .build();

        let edit_button = gtk::Button::with_label("Edit…");
        let archive_button = gtk::Button::with_label("Archive");
        let actions = gtk::Box::builder().spacing(6).build();
        let board_button = gtk::Button::with_label("Open Board");
        actions.append(&edit_button);
        actions.append(&archive_button);
        actions.append(&board_button);

        let link_button = gtk::Button::with_label("Link Repository…");
        let repositories = Card::plain("Repositories", None);
        repositories.add_action(&link_button);

        let links = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        let links_frame = gtk::Frame::builder()
            .child(&links)
            .css_classes(["dl-bare"])
            .build();
        let no_links = gtk::Label::builder()
            .label("No repositories linked yet.")
            .xalign(0.0)
            .css_classes(["dl-meta", "dl-card-note"])
            .build();
        repositories.append(&no_links);
        repositories.append(&links_frame);

        let title_row = gtk::Box::builder().spacing(8).build();
        title_row.append(&title);
        title_row.append(&badge);

        // A header band with the project's own facts, then cards for what
        // belongs to it.
        let header = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .css_classes(["dl-detail-header"])
            .build();
        header.append(&title_row);
        header.append(&description);
        header.append(&meta);
        header.append(&actions);
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(16)
            .margin_top(16)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .build();
        body.append(repositories.widget());
        let overview = ProjectOverviewPanel::new(ctx);
        body.append(overview.widget());
        let actions = NextActionsPanel::new(ctx);
        body.append(actions.widget());
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["dl-canvas"])
            .build();
        content.append(&header);
        content.append(&body);

        let root = gtk::Stack::builder().hexpand(true).vexpand(true).build();
        root.add_named(
            &status_page(
                "folder-symbolic",
                "No project selected",
                "Select a project to see its details, or create a new one.",
                None,
            ),
            Some(NO_SELECTION),
        );
        root.add_named(
            &gtk::ScrolledWindow::builder().child(&content).build(),
            Some(DETAIL),
        );
        root.set_visible_child_name(NO_SELECTION);

        Self {
            root,
            title,
            badge,
            description,
            meta,
            edit_button,
            archive_button,
            board_button,
            link_button,
            links,
            links_frame,
            no_links,
            overview,
            actions,
        }
    }
}
