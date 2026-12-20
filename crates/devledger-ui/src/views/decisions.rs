//! The Decisions section: browse, search, read, write and delete
//! architectural decision records.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use devledger_application::ApplicationResult;
use devledger_application::ports::{ActionScope, ArchiveFilter};
use devledger_domain::decisions::{Decision, DecisionId, DecisionInput, DecisionStatus, TextField};
use devledger_domain::journal::JournalEntryId;
use devledger_domain::next_actions::NextActionInput;
use devledger_domain::projects::ProjectId;
use devledger_domain::repositories::RepositoryId;
use gtk::gio;
use gtk::prelude::*;
use gtk4 as gtk;

use super::journal::{dropdown, field, label, page_with_actions, scrolled, set_options};
use super::{NextActionsPanel, PanelContext, compact, heading, parent_window};
use crate::action_roles::Role;
use crate::components::{
    ActionBar, MasterList, MasterListConfig, RowContent, delete_button, first_available, fit_width,
    status_page,
};
use crate::context::UiContext;
use crate::decisions::{self, Filter, LinkNames};
use crate::errors::user_message;
use crate::format;
use crate::markdown_view::MarkdownView;

const NOT_RECORDED: &str = "Not recorded";

/// A list row: a decision with its texts worked out.
struct DecisionRow {
    decision: Decision,
    title: String,
    subtitle: String,
    search: String,
}

fn decision_row(row: &DecisionRow) -> RowContent {
    RowContent {
        title: row.title.clone(),
        subtitle: row.subtitle.clone(),
        dimmed: decisions::is_dimmed(&row.decision),
    }
}

fn decision_search_text(row: &DecisionRow) -> String {
    row.search.clone()
}

/// Everything one load of the section reads.
struct Loaded {
    decisions: Vec<Decision>,
    projects: Vec<(ProjectId, String)>,
    repositories: Vec<(RepositoryId, String)>,
    entries: Vec<(JournalEntryId, String)>,
}

/// A decision being written or changed.
struct Session {
    /// `None` while writing a new decision.
    id: Option<DecisionId>,
    /// What the editor held when it opened, to tell whether anything changed.
    original: DecisionInput,
}

struct ReaderSection {
    field: TextField,
    root: gtk::Box,
    body: MarkdownView,
}

struct Reader {
    root: gtk::Box,
    title: gtk::Label,
    meta: gtk::Label,
    sections: Vec<ReaderSection>,
    related: gtk::Box,
    related_list: gtk::Label,
    nothing_written: gtk::Label,
    actions: NextActionsPanel,
}

struct EditorSection {
    field: TextField,
    text: gtk::TextView,
    preview: MarkdownView,
    pages: gtk::Stack,
}

struct Editor {
    root: gtk::Box,
    title: gtk::Entry,
    status: gtk::DropDown,
    project: gtk::DropDown,
    repository: gtk::DropDown,
    replaced_by: gtk::DropDown,
    replaced_by_field: gtk::Box,
    preview_toggle: gtk::ToggleButton,
    sections: Vec<EditorSection>,
    related_chips: gtk::Box,
    related_add: gtk::DropDown,
    error: gtk::Label,
}

struct Inner {
    ctx: UiContext,
    root: gtk::Paned,
    list: Rc<MasterList<DecisionRow>>,
    new_button: gtk::Button,
    project_filter: gtk::DropDown,
    status_filter: gtk::DropDown,
    pages: gtk::Stack,
    reader: Reader,
    editor: Editor,
    edit_button: gtk::Button,
    delete_button: gtk::Button,
    save_button: gtk::Button,
    cancel_button: gtk::Button,

    decisions: RefCell<Vec<Decision>>,
    projects: RefCell<Vec<(ProjectId, String)>>,
    repositories: RefCell<Vec<(RepositoryId, String)>>,
    entries: RefCell<Vec<(JournalEntryId, String)>>,
    /// Candidates behind the "replaced by" menu (after "Not recorded").
    replacements: RefCell<Vec<(DecisionId, String)>>,
    /// Entries offered behind the "add a related note" menu.
    offered_entries: RefCell<Vec<JournalEntryId>>,
    /// The entries linked in the editor right now.
    related: RefCell<Vec<JournalEntryId>>,
    filter: Cell<Filter>,
    selected: Cell<Option<DecisionId>>,
    /// A new decision asked for from elsewhere; the editor opens with it as
    /// soon as the lists it needs have been read.
    pending_new: RefCell<Option<DecisionInput>>,
    session: RefCell<Option<Session>>,
    /// Set while code, not the person, changes a control.
    updating: Cell<bool>,
    generation: Cell<u64>,
}

/// The Decisions section.
#[derive(Clone)]
pub struct DecisionsView {
    inner: Rc<Inner>,
}

fn markdown(ctx: &UiContext) -> MarkdownView {
    let banner = ctx.banner().clone();
    MarkdownView::new(Rc::new(move |url| {
        banner.show_error(&format!(
            "Couldn’t open a web browser. The address is {url}."
        ));
    }))
}

fn index(position: u32) -> usize {
    usize::try_from(position).unwrap_or(usize::MAX)
}

/// Position of the item with `wanted` in `items`, counted after one fixed
/// first menu entry.
fn menu_index<T: PartialEq + Copy>(items: &[(T, String)], wanted: Option<T>) -> u32 {
    wanted
        .and_then(|w| items.iter().position(|(id, _)| *id == w))
        .map_or(0, |i| u32::try_from(i + 1).unwrap_or(0))
}

impl Reader {
    fn new(ctx: &UiContext) -> Self {
        let title = label(&["dl-detail-title"]);
        let meta = label(&["dl-meta"]);

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .build();
        let mut sections = Vec::new();
        for field in TextField::ALL {
            let root = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(4)
                .css_classes(["dl-paper"])
                .build();
            root.append(&heading(decisions::section_label(field)));
            let body = markdown(ctx);
            root.append(body.widget());
            content.append(&root);
            sections.push(ReaderSection { field, root, body });
        }
        let nothing_written = label(&["dim-label"]);
        nothing_written.set_text("Nothing has been written in this decision yet. Use Edit.");
        content.append(&nothing_written);

        let related = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .build();
        related.add_css_class("dl-paper");
        related.append(&heading("Related journal entries"));
        let related_list = label(&[]);
        related.append(&related_list);
        content.append(&related);

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        root.append(&title);
        root.append(&meta);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        root.append(&scrolled(&content));
        let actions = NextActionsPanel::new(ctx);
        root.append(&compact(&actions));
        Self {
            root,
            title,
            meta,
            sections,
            related,
            related_list,
            nothing_written,
            actions,
        }
    }
}

impl Editor {
    #[allow(clippy::too_many_lines)] // building widgets reads best in one place
    fn new(ctx: &UiContext) -> Self {
        let title = gtk::Entry::builder()
            .placeholder_text("What was decided?")
            .max_length(200)
            .build();
        let status = dropdown(
            &DecisionStatus::ALL
                .iter()
                .map(|s| decisions::status_label(*s))
                .collect::<Vec<_>>(),
        );
        let project = dropdown(&["(no projects)"]);
        let repository = dropdown(&["No repository"]);
        let replaced_by = dropdown(&[NOT_RECORDED]);
        let preview_toggle = gtk::ToggleButton::builder()
            .label("Preview")
            .tooltip_text("Show how the decision will look")
            .halign(gtk::Align::End)
            .build();

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .build();
        root.append(&field("Title", &title));

        let links = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .min_children_per_line(1)
            .max_children_per_line(4)
            .row_spacing(6)
            .column_spacing(10)
            .homogeneous(true)
            .build();
        let replaced_by_field = field("Replaced by", &replaced_by);
        for child in [
            field("Status", &status),
            field("Project", &project),
            field("Repository", &repository),
            replaced_by_field.clone(),
        ] {
            links.append(&child);
        }
        root.append(&links);

        let header = gtk::Box::builder().spacing(8).build();
        header.append(
            &gtk::Label::builder()
                .label("Write each part in Markdown")
                .xalign(0.0)
                .hexpand(true)
                .css_classes(["dim-label", "caption"])
                .build(),
        );
        header.append(&preview_toggle);
        root.append(&header);

        let mut sections = Vec::new();
        for field_kind in TextField::ALL {
            let text = gtk::TextView::builder()
                .wrap_mode(gtk::WrapMode::WordChar)
                .accepts_tab(false)
                .left_margin(6)
                .right_margin(6)
                .top_margin(6)
                .bottom_margin(6)
                .monospace(true)
                .height_request(96)
                .build();
            text.update_property(&[gtk::accessible::Property::Label(&format!(
                "{}, written in Markdown",
                decisions::section_label(field_kind)
            ))]);
            let preview = markdown(ctx);
            let pages = gtk::Stack::new();
            pages.add_named(&gtk::Frame::builder().child(&text).build(), Some("edit"));
            pages.add_named(
                &gtk::Frame::builder().child(preview.widget()).build(),
                Some("preview"),
            );
            root.append(&field(decisions::section_label(field_kind), &pages));
            sections.push(EditorSection {
                field: field_kind,
                text,
                preview,
                pages,
            });
        }

        let related_chips = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .build();
        let related_add = dropdown(&["Add a related journal entry…"]);
        related_add.set_enable_search(true);
        related_add.set_expression(Some(gtk::PropertyExpression::new(
            gtk::StringObject::static_type(),
            None::<gtk::Expression>,
            "string",
        )));
        let related_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .build();
        related_box.append(&related_chips);
        related_box.append(&related_add);
        root.append(&field("Related journal entries", &related_box));

        let error = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["error"])
            .visible(false)
            .build();
        root.append(&error);

        Self {
            root,
            title,
            status,
            project,
            repository,
            replaced_by,
            replaced_by_field,
            preview_toggle,
            sections,
            related_chips,
            related_add,
            error,
        }
    }

    fn text_of(section: &EditorSection) -> String {
        let buffer = section.text.buffer();
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .to_string()
    }

    fn show_error(&self, message: Option<&str>) {
        self.error.set_text(message.unwrap_or(""));
        self.error.set_visible(message.is_some());
    }
}

impl DecisionsView {
    #[allow(clippy::too_many_lines)] // building widgets reads best in one place
    pub fn new(ctx: &UiContext) -> Self {
        let list = MasterList::new(MasterListConfig {
            row: decision_row,
            search_text: decision_search_text,
            search_placeholder: "Search decisions",
            empty_icon: "emblem-important-symbolic",
            empty_title: "No decisions to show",
            empty_description: "Use New Decision to record a consequential choice and why it was made. If filters are set, loosen them.",
        });
        let new_button = gtk::Button::builder()
            .label("New Decision")
            .css_classes(["suggested-action"])
            .tooltip_text("Write a new decision record")
            .build();
        let project_filter = dropdown(&["Any project"]);
        project_filter.update_property(&[gtk::accessible::Property::Label("Filter by project")]);
        let mut status_options = vec!["Any status"];
        status_options.extend(
            DecisionStatus::ALL
                .iter()
                .map(|s| decisions::status_label(*s)),
        );
        let status_filter = dropdown(&status_options);
        status_filter.update_property(&[gtk::accessible::Property::Label("Filter by status")]);

        // The new button sits beside the search box, the filters under it.
        list.toolbar().append(&new_button);
        list.add_secondary(&project_filter);
        list.add_secondary(&status_filter);
        let left = list.widget().clone();

        let reader = Reader::new(ctx);
        let editor = Editor::new(ctx);
        let edit_button = gtk::Button::with_label("Edit");
        let delete_button = delete_button("Delete this decision");
        let save_button = gtk::Button::builder()
            .label("Save")
            .tooltip_text("Save (Ctrl+S)")
            .build();
        let cancel_button = gtk::Button::with_label("Cancel");
        let read_bar = ActionBar::new(
            "Decision",
            &[
                (&edit_button, Role::Secondary),
                (&delete_button, Role::Destructive),
            ],
        );
        let edit_bar = ActionBar::new(
            "Editing decision",
            &[
                (&cancel_button, Role::Secondary),
                (&save_button, Role::Primary),
            ],
        );

        let pages = gtk::Stack::builder()
            .hexpand(true)
            .vexpand(true)
            // Size to the page being shown, not the widest page (the editor).
            .hhomogeneous(false)
            .build();
        pages.add_named(
            &status_page(
                first_available(&["emblem-important-symbolic", "dialog-information-symbolic"]),
                "No decision selected",
                "Select a decision to read it, or use New Decision.",
                None,
            ),
            Some("empty"),
        );
        pages.add_named(&page_with_actions(&reader.root, &read_bar), Some("view"));
        pages.add_named(
            &page_with_actions(&scrolled(&editor.root), &edit_bar),
            Some("edit"),
        );
        pages.set_visible_child_name("empty");

        let root = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .start_child(&left)
            .end_child(&fit_width(&pages))
            .position(380)
            .shrink_start_child(false)
            .resize_start_child(false)
            .build();

        let inner = Rc::new(Inner {
            ctx: ctx.clone(),
            root,
            list,
            new_button,
            project_filter,
            status_filter,
            pages,
            reader,
            editor,
            edit_button,
            delete_button,
            save_button,
            cancel_button,
            decisions: RefCell::new(Vec::new()),
            projects: RefCell::new(Vec::new()),
            repositories: RefCell::new(Vec::new()),
            entries: RefCell::new(Vec::new()),
            replacements: RefCell::new(Vec::new()),
            offered_entries: RefCell::new(Vec::new()),
            related: RefCell::new(Vec::new()),
            filter: Cell::new(Filter::default()),
            selected: Cell::new(None),
            pending_new: RefCell::new(None),
            session: RefCell::new(None),
            updating: Cell::new(false),
            generation: Cell::new(0),
        });
        Self::wire(&inner);
        Self { inner }
    }

    #[must_use]
    pub fn widget(&self) -> &gtk::Paned {
        &self.inner.root
    }

    /// Re-reads the decisions. Does nothing while one is being edited, so
    /// that entering the section never discards what was typed.
    pub fn reload(&self) {
        self.inner.reload();
    }

    /// Opens the editor on a new decision that starts with `prefill` (the
    /// project, say), once the lists it needs are read. Returns `false`,
    /// changing nothing, while another decision is being edited.
    pub fn start_decision(&self, prefill: DecisionInput) -> bool {
        self.inner.start_decision(prefill)
    }

    /// Selects a decision for a search result. Returns `false`, changing
    /// nothing, while a decision is being edited.
    pub fn focus(&self, id: DecisionId) -> bool {
        self.inner.focus_decision(id)
    }

    #[allow(clippy::too_many_lines)] // one place that connects every control
    fn wire(this: &Rc<Inner>) {
        this.list.connect_retry({
            let this = Rc::clone(this);
            move || this.reload()
        });
        this.list.connect_selection_changed({
            let this = Rc::clone(this);
            move |row| this.on_selection(row.map(|row| row.decision.id))
        });
        this.new_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.begin_edit(None, None)
        });
        for dropdown in [&this.project_filter, &this.status_filter] {
            dropdown.connect_selected_notify({
                let this = Rc::clone(this);
                move |_| this.on_filters_changed()
            });
        }
        this.edit_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| {
                let decision = this.selected.get().and_then(|id| this.find(id));
                if let Some(decision) = decision {
                    this.begin_edit(Some(&decision), None);
                }
            }
        });
        this.delete_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.confirm_delete()
        });
        this.save_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.save()
        });
        this.cancel_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.cancel()
        });
        this.editor.preview_toggle.connect_toggled({
            let this = Rc::clone(this);
            move |toggle| {
                for section in &this.editor.sections {
                    if toggle.is_active() {
                        section.preview.set_markdown(&Editor::text_of(section));
                        section.pages.set_visible_child_name("preview");
                    } else {
                        section.pages.set_visible_child_name("edit");
                    }
                }
            }
        });
        this.editor.status.connect_selected_notify({
            let this = Rc::clone(this);
            move |_| {
                this.update_replaced_by_visibility();
                this.editor.show_error(None);
            }
        });
        this.editor.project.connect_selected_notify({
            let this = Rc::clone(this);
            move |_| {
                // Only a new decision can still choose its project; its
                // replacement must come from the same one.
                let is_new = this
                    .session
                    .borrow()
                    .as_ref()
                    .is_some_and(|session| session.id.is_none());
                if !this.updating.get() && is_new {
                    this.fill_replacement_menu(this.chosen_project(), None, None);
                }
                this.editor.show_error(None);
            }
        });
        this.editor.related_add.connect_selected_notify({
            let this = Rc::clone(this);
            move |menu| {
                if this.updating.get() {
                    return;
                }
                let picked = match menu.selected() {
                    0 => return,
                    n => this.offered_entries.borrow().get(index(n - 1)).copied(),
                };
                if let Some(id) = picked {
                    this.related.borrow_mut().push(id);
                    this.render_related();
                    this.editor.show_error(None);
                }
            }
        });
        // A message about what was typed is stale as soon as anything changes.
        this.editor.title.connect_changed({
            let this = Rc::clone(this);
            move |_| this.editor.show_error(None)
        });
        for section in &this.editor.sections {
            section.text.buffer().connect_changed({
                let this = Rc::clone(this);
                move |_| this.editor.show_error(None)
            });
        }
        for menu in [&this.editor.repository, &this.editor.replaced_by] {
            menu.connect_selected_notify({
                let this = Rc::clone(this);
                move |_| this.editor.show_error(None)
            });
        }

        // Ctrl+S saves from anywhere in the editor.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let this = Rc::clone(this);
            move |_, key, _, state| {
                let ctrl = state.contains(gtk::gdk::ModifierType::CONTROL_MASK);
                if ctrl && matches!(key, gtk::gdk::Key::s | gtk::gdk::Key::S) {
                    this.save();
                    return gtk::glib::Propagation::Stop;
                }
                gtk::glib::Propagation::Proceed
            }
        });
        this.editor.root.add_controller(keys);
    }
}

impl Inner {
    fn editing(&self) -> bool {
        self.session.borrow().is_some()
    }

    fn find(&self, id: DecisionId) -> Option<Decision> {
        self.decisions.borrow().iter().find(|d| d.id == id).cloned()
    }

    /// Selects `id` for a search result: clears every filter and the search
    /// box so nothing hides it. Refused while a decision is being edited.
    fn focus_decision(self: &Rc<Self>, id: DecisionId) -> bool {
        if self.editing() {
            return false;
        }
        self.list.clear_search();
        self.list.reveal_selection_on_next_load();
        self.updating.set(true);
        self.project_filter.set_selected(0);
        self.status_filter.set_selected(0);
        self.updating.set(false);
        self.filter.set(Filter::default());
        self.selected.set(Some(id));
        self.reload();
        true
    }

    // ---------------------------------------------------------- loading

    fn reload(self: &Rc<Self>) {
        if self.editing() {
            return;
        }
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.list.show_loading_if_first_load();

        let this = Rc::clone(self);
        self.ctx.call(
            |services| -> ApplicationResult<Loaded> {
                Ok(Loaded {
                    decisions: services.decisions.list()?,
                    projects: services
                        .projects
                        .list_projects(ArchiveFilter::IncludeArchived)?
                        .into_iter()
                        .map(|p| (p.id, p.name.to_string()))
                        .collect(),
                    repositories: services
                        .repositories
                        .list_repositories()?
                        .into_iter()
                        .map(|r| (r.id, r.name.to_string()))
                        .collect(),
                    entries: services
                        .journal
                        .list()?
                        .into_iter()
                        .map(|e| (e.id, e.title.to_string()))
                        .collect(),
                })
            },
            move |result| {
                if this.generation.get() != generation || this.editing() {
                    return;
                }
                match result {
                    Ok(loaded) => this.apply_loaded(loaded),
                    Err(error) => {
                        // Do not open an editor later, out of the blue.
                        this.pending_new.borrow_mut().take();
                        this.list.show_error(&user_message(&error));
                    }
                }
            },
        );
    }

    fn apply_loaded(self: &Rc<Self>, loaded: Loaded) {
        *self.decisions.borrow_mut() = loaded.decisions;
        *self.projects.borrow_mut() = loaded.projects;
        *self.repositories.borrow_mut() = loaded.repositories;
        *self.entries.borrow_mut() = loaded.entries;
        self.refresh_project_filter();
        self.render_list();
        let prefill = self.pending_new.borrow_mut().take();
        if let Some(prefill) = prefill {
            self.begin_edit(None, Some(&prefill));
        }
    }

    /// Rebuilds the project filter, keeping the chosen project if it exists.
    fn refresh_project_filter(&self) {
        let projects = self.projects.borrow();
        let mut filter = self.filter.get();
        if filter
            .project
            .is_some_and(|chosen| !projects.iter().any(|(id, _)| *id == chosen))
        {
            filter.project = None;
            self.filter.set(filter);
        }
        let mut options = vec!["Any project".to_owned()];
        options.extend(projects.iter().map(|(_, name)| name.clone()));
        self.updating.set(true);
        set_options(&self.project_filter, &options);
        self.project_filter
            .set_selected(menu_index(&projects, filter.project));
        self.updating.set(false);
    }

    fn on_filters_changed(self: &Rc<Self>) {
        if self.updating.get() {
            return;
        }
        let project = match self.project_filter.selected() {
            0 => None,
            n => self.projects.borrow().get(index(n - 1)).map(|(id, _)| *id),
        };
        let status = match self.status_filter.selected() {
            0 => None,
            n => DecisionStatus::ALL.get(index(n - 1)).copied(),
        };
        self.filter.set(Filter { project, status });
        self.render_list();
    }

    fn project_name(&self, id: ProjectId) -> String {
        self.projects
            .borrow()
            .iter()
            .find(|(p, _)| *p == id)
            .map_or_else(
                || "(no longer available)".to_owned(),
                |(_, name)| name.clone(),
            )
    }

    fn repository_name(&self, id: RepositoryId) -> String {
        self.repositories
            .borrow()
            .iter()
            .find(|(r, _)| *r == id)
            .map_or_else(
                || "(no longer available)".to_owned(),
                |(_, name)| name.clone(),
            )
    }

    fn render_list(self: &Rc<Self>) {
        let filter = self.filter.get();
        let rows: Vec<DecisionRow> = self
            .decisions
            .borrow()
            .iter()
            .filter(|decision| filter.matches(decision))
            .map(|decision| {
                let project = self.project_name(decision.project);
                DecisionRow {
                    title: decisions::row_title(decision),
                    subtitle: decisions::row_subtitle(decision, &project, &format::timestamp),
                    search: decisions::search_text(decision, &project),
                    decision: decision.clone(),
                }
            })
            .collect();
        let wanted = self.selected.get();
        let reselected = self
            .list
            .set_items(rows, |row| Some(row.decision.id) == wanted);
        if let (true, Some(id)) = (reselected, wanted) {
            self.show_decision_by_id(id);
        } else {
            self.selected.set(None);
            self.pages.set_visible_child_name("empty");
        }
    }

    // --------------------------------------------------------- reading

    fn on_selection(self: &Rc<Self>, id: Option<DecisionId>) {
        if self.editing() {
            return;
        }
        self.selected.set(id);
        match id {
            Some(id) => self.show_decision_by_id(id),
            None => self.pages.set_visible_child_name("empty"),
        }
    }

    fn show_decision_by_id(&self, id: DecisionId) {
        match self.find(id) {
            Some(decision) => self.show_decision(&decision),
            None => self.pages.set_visible_child_name("empty"),
        }
    }

    fn show_decision(&self, decision: &Decision) {
        let project = self.project_name(decision.project);
        let repository = decision.repository.map(|id| self.repository_name(id));
        let replacement = decision.superseded_by.map(|id| {
            self.find(id).map_or_else(
                || "(no longer available)".to_owned(),
                |d| decisions::row_title(&d),
            )
        });
        let names = LinkNames {
            project: &project,
            repository: repository.as_deref(),
            replacement: replacement.as_deref(),
        };
        self.reader.title.set_text(&decisions::row_title(decision));
        self.reader
            .meta
            .set_text(&decisions::meta_lines(decision, names, &format::timestamp).join("\n"));

        let mut any_text = false;
        for section in &self.reader.sections {
            let text = decision.text(section.field);
            section.root.set_visible(!text.trim().is_empty());
            any_text |= !text.trim().is_empty();
            section.body.set_markdown(text);
        }
        self.reader.nothing_written.set_visible(!any_text);

        let entries = self.entries.borrow();
        let titles: Vec<String> = decision
            .related_entries
            .iter()
            .map(|id| format!("• {}", decisions::entry_title(&entries, *id)))
            .collect();
        self.reader.related.set_visible(!titles.is_empty());
        self.reader.related_list.set_text(&titles.join("\n"));
        self.reader.actions.show(PanelContext {
            scope: ActionScope::Decision(decision.id),
            links: NextActionInput {
                project: Some(decision.project),
                repository: decision.repository,
                decision: Some(decision.id),
                ..NextActionInput::default()
            },
        });
        self.pages.set_visible_child_name("view");
    }

    // --------------------------------------------------------- editing

    fn chosen_project(&self) -> Option<ProjectId> {
        self.projects
            .borrow()
            .get(index(self.editor.project.selected()))
            .map(|(id, _)| *id)
    }

    fn update_replaced_by_visibility(&self) {
        let superseded = DecisionStatus::ALL
            .get(index(self.editor.status.selected()))
            .is_some_and(|s| *s == DecisionStatus::Superseded);
        self.editor.replaced_by_field.set_visible(superseded);
    }

    /// Offers the other decisions of `project` as the replacement.
    fn fill_replacement_menu(
        &self,
        project: Option<ProjectId>,
        this: Option<DecisionId>,
        selected: Option<DecisionId>,
    ) {
        let candidates = project.map_or_else(Vec::new, |project| {
            decisions::replacement_candidates(&self.decisions.borrow(), project, this)
        });
        let mut options = vec![NOT_RECORDED.to_owned()];
        options.extend(candidates.iter().map(|(_, name)| name.clone()));
        let position = menu_index(&candidates, selected);
        *self.replacements.borrow_mut() = candidates;
        let before = self.updating.replace(true);
        set_options(&self.editor.replaced_by, &options);
        self.editor.replaced_by.set_selected(position);
        self.updating.set(before);
    }

    /// Rebuilds the linked-entry rows and the menu of entries still to add.
    fn render_related(self: &Rc<Self>) {
        let chips = &self.editor.related_chips;
        while let Some(child) = chips.first_child() {
            chips.remove(&child);
        }
        let entries = self.entries.borrow().clone();
        for id in self.related.borrow().iter().copied() {
            let row = gtk::Box::builder().spacing(6).build();
            row.append(
                &gtk::Label::builder()
                    .label(decisions::entry_title(&entries, id))
                    .xalign(0.0)
                    .hexpand(true)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .build(),
            );
            let remove = gtk::Button::builder()
                .label("Remove")
                .css_classes(["flat", "caption"])
                .tooltip_text("Remove this link (the journal entry is kept)")
                .build();
            remove.connect_clicked({
                let this = Rc::clone(self);
                move |_| {
                    this.related.borrow_mut().retain(|linked| *linked != id);
                    this.render_related();
                    this.editor.show_error(None);
                }
            });
            row.append(&remove);
            chips.append(&row);
        }

        let offered = decisions::unlinked_entries(&entries, &self.related.borrow());
        let mut options = vec!["Add a related journal entry…".to_owned()];
        options.extend(offered.iter().map(|(_, title)| title.clone()));
        *self.offered_entries.borrow_mut() = offered.iter().map(|(id, _)| *id).collect();
        let before = self.updating.replace(true);
        set_options(&self.editor.related_add, &options);
        self.editor.related_add.set_selected(0);
        self.updating.set(before);
    }

    /// What the editor holds now, as input for the service.
    fn read_input(&self) -> DecisionInput {
        let editor = &self.editor;
        let status = DecisionStatus::ALL
            .get(index(editor.status.selected()))
            .copied()
            .unwrap_or_default();
        let repository = match editor.repository.selected() {
            0 => None,
            n => self
                .repositories
                .borrow()
                .get(index(n - 1))
                .map(|(id, _)| *id),
        };
        // A replacement only means something for a superseded decision.
        let superseded_by = match (status, editor.replaced_by.selected()) {
            (DecisionStatus::Superseded, n) if n > 0 => self
                .replacements
                .borrow()
                .get(index(n - 1))
                .map(|(id, _)| *id),
            _ => None,
        };
        let mut input = DecisionInput {
            title: editor.title.text().to_string(),
            status,
            project: self.chosen_project(),
            repository,
            superseded_by,
            related_entries: self.related.borrow().clone(),
            ..DecisionInput::default()
        };
        for section in &editor.sections {
            input.set_text(section.field, Editor::text_of(section));
        }
        input
    }

    /// Writes a new decision that starts with `prefill`. The editor needs the
    /// project and repository lists, which a load reads, so it opens when
    /// that load arrives (the same pattern as the Journal's, P43).
    fn start_decision(self: &Rc<Self>, prefill: DecisionInput) -> bool {
        if self.editing() {
            return false;
        }
        *self.pending_new.borrow_mut() = Some(prefill);
        self.reload();
        true
    }

    fn begin_edit(self: &Rc<Self>, decision: Option<&Decision>, prefill: Option<&DecisionInput>) {
        if decision.is_none() && self.projects.borrow().is_empty() {
            self.ctx
                .banner()
                .show_error("Create a project first. Every decision belongs to one project.");
            return;
        }
        let editor = &self.editor;
        let input = decision
            .map(Decision::to_input)
            .or_else(|| prefill.cloned())
            .unwrap_or_default();
        self.updating.set(true);
        editor.title.set_text(&input.title);
        for section in &editor.sections {
            section.text.buffer().set_text(input.text(section.field));
            section.pages.set_visible_child_name("edit");
        }
        editor.preview_toggle.set_active(false);
        let status_index = DecisionStatus::ALL
            .iter()
            .position(|s| *s == input.status)
            .unwrap_or(0);
        editor
            .status
            .set_selected(u32::try_from(status_index).unwrap_or(0));

        // Projects (none to leave out: a decision always has one).
        let project_names: Vec<String> = self
            .projects
            .borrow()
            .iter()
            .map(|(_, name)| name.clone())
            .collect();
        set_options(&editor.project, &project_names);
        let project_index = decisions::starting_project(
            &self.projects.borrow(),
            input.project,
            self.filter.get().project,
        );
        editor
            .project
            .set_selected(u32::try_from(project_index).unwrap_or(0));
        editor.project.set_sensitive(decision.is_none());

        let mut repositories = vec!["No repository".to_owned()];
        repositories.extend(self.repositories.borrow().iter().map(|(_, n)| n.clone()));
        set_options(&editor.repository, &repositories);
        editor
            .repository
            .set_selected(menu_index(&self.repositories.borrow(), input.repository));

        self.fill_replacement_menu(
            self.chosen_project(),
            decision.map(|d| d.id),
            input.superseded_by,
        );
        self.related.borrow_mut().clone_from(&input.related_entries);
        self.render_related();
        self.update_replaced_by_visibility();
        editor.show_error(None);
        self.updating.set(false);

        // What the editor holds, as the service will see it, is the baseline
        // for "did anything change".
        let original = self.read_input();
        *self.session.borrow_mut() = Some(Session {
            id: decision.map(|d| d.id),
            original,
        });
        self.set_browsing_enabled(false);
        self.pages.set_visible_child_name("edit");
        editor.title.grab_focus();
    }

    /// While a decision is open for editing, nothing else can be selected, so
    /// typed text is never lost by a stray click.
    fn set_browsing_enabled(&self, enabled: bool) {
        self.list.widget().set_sensitive(enabled);
        self.new_button.set_sensitive(enabled);
        self.project_filter.set_sensitive(enabled);
        self.status_filter.set_sensitive(enabled);
    }

    fn end_edit(self: &Rc<Self>) {
        *self.session.borrow_mut() = None;
        self.set_browsing_enabled(true);
        match self.selected.get() {
            Some(id) => self.show_decision_by_id(id),
            None => self.pages.set_visible_child_name("empty"),
        }
    }

    fn cancel(self: &Rc<Self>) {
        let changed = self
            .session
            .borrow()
            .as_ref()
            .is_some_and(|session| session.original != self.read_input());
        if !changed {
            self.end_edit();
            return;
        }
        let dialog = gtk::AlertDialog::builder()
            .message("Discard your changes?")
            .detail("What you typed in this decision has not been saved.")
            .buttons(["Keep Editing", "Discard"])
            .cancel_button(0)
            .default_button(0)
            .modal(true)
            .build();
        let this = Rc::clone(self);
        dialog.choose(
            parent_window(&self.root).as_ref(),
            gio::Cancellable::NONE,
            move |answer| {
                if answer.is_ok_and(|button| button == 1) {
                    this.end_edit();
                }
            },
        );
    }

    fn save(self: &Rc<Self>) {
        let Some(id) = self.session.borrow().as_ref().map(|s| s.id) else {
            return;
        };
        let input = self.read_input();
        self.save_button.set_sensitive(false);
        self.editor.show_error(None);
        let this = Rc::clone(self);
        self.ctx.call(
            move |services| match id {
                Some(id) => services.decisions.update(id, &input),
                None => services.decisions.create(&input),
            },
            move |result| {
                this.save_button.set_sensitive(true);
                match result {
                    Ok(decision) => {
                        this.selected.set(Some(decision.id));
                        *this.session.borrow_mut() = None;
                        this.set_browsing_enabled(true);
                        this.ctx.banner().show_info("Decision saved.");
                        this.reload();
                    }
                    // Stay in the editor: nothing typed is lost.
                    Err(error) => this.editor.show_error(Some(&user_message(&error))),
                }
            },
        );
    }

    // -------------------------------------------------------- deleting

    fn confirm_delete(self: &Rc<Self>) {
        let Some(decision) = self.selected.get().and_then(|id| self.find(id)) else {
            return;
        };
        let dialog = gtk::AlertDialog::builder()
            .message("Delete this decision?")
            .detail(format!(
                "“{}” will be deleted. This cannot be undone. Its number, ADR {}, will not be used again.",
                decision.title, decision.number
            ))
            .buttons(["Cancel", "Delete"])
            .cancel_button(0)
            .default_button(0)
            .modal(true)
            .build();
        let this = Rc::clone(self);
        dialog.choose(
            parent_window(&self.root).as_ref(),
            gio::Cancellable::NONE,
            move |answer| {
                if answer.is_ok_and(|button| button == 1) {
                    this.delete(decision.id);
                }
            },
        );
    }

    fn delete(self: &Rc<Self>, id: DecisionId) {
        let this = Rc::clone(self);
        self.ctx.call(
            move |services| services.decisions.delete(id),
            move |result| match result {
                Ok(()) => {
                    this.selected.set(None);
                    this.ctx.banner().show_info("Decision deleted.");
                    this.reload();
                }
                Err(error) => this.ctx.banner().show_error(&user_message(&error)),
            },
        );
    }
}
