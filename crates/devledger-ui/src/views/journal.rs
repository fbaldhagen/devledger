//! The Journal section: browse, search, read, write and delete engineering
//! notes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use devledger_application::ApplicationResult;
use devledger_application::ports::{
    ActionScope, ArchiveFilter, DecisionSummary, SearchTarget, TagCount,
};
use devledger_domain::journal::{EntryInput, FollowUp, JournalEntry, JournalEntryId};
use devledger_domain::next_actions::NextActionInput;
use devledger_domain::projects::ProjectId;
use devledger_domain::repositories::RepositoryId;
use gtk::gio;
use gtk::prelude::*;
use gtk4 as gtk;

use super::{NextActionsPanel, PanelContext, compact, parent_window};
use crate::action_roles::Role;
use crate::components::{
    ActionBar, MasterList, MasterListConfig, RowContent, delete_button, first_available, fit_width,
    status_page,
};
use crate::context::UiContext;
use crate::errors::user_message;
use crate::format;
use crate::journal::{self, Filter, FollowUpFilter};
use crate::links;
use crate::markdown_view::MarkdownView;

const MAX_SUGGESTIONS: usize = 8;
const FOLLOW_UP_CHOICES: [FollowUp; 3] = [FollowUp::None, FollowUp::Open, FollowUp::Done];

/// A function the window hands to the view, filled in after construction.
type Callback<T> = RefCell<Option<Rc<dyn Fn(T)>>>;

/// A list row: an entry with its second line worked out.
struct EntryRow {
    entry: JournalEntry,
    subtitle: String,
}

fn entry_row(row: &EntryRow) -> RowContent {
    RowContent {
        title: row.entry.title.to_string(),
        subtitle: row.subtitle.clone(),
        dimmed: row.entry.follow_up == FollowUp::Done,
    }
}

fn entry_search_text(row: &EntryRow) -> String {
    journal::search_text(&row.entry)
}

/// Everything one load of the section reads.
struct Loaded {
    entries: Vec<JournalEntry>,
    tags: Vec<TagCount>,
    projects: Vec<(ProjectId, String)>,
    repositories: Vec<(RepositoryId, String)>,
}

/// An entry being written or changed.
struct Session {
    /// `None` while writing a new entry.
    id: Option<JournalEntryId>,
    /// What the editor held when it opened, to tell whether anything changed.
    original: EntryInput,
}

struct Reader {
    root: gtk::Box,
    title: gtk::Label,
    meta: gtk::Label,
    tags: gtk::Label,
    body: MarkdownView,
    /// "Mentioned in N decisions" and one link per decision; hidden when
    /// nothing mentions the entry.
    mentions: gtk::Box,
    mention_links: gtk::Box,
    mention_heading: gtk::Label,
    actions: NextActionsPanel,
}

struct Editor {
    root: gtk::Box,
    title: gtk::Entry,
    body: gtk::TextView,
    preview: MarkdownView,
    body_pages: gtk::Stack,
    preview_toggle: gtk::ToggleButton,
    tags: gtk::Entry,
    suggestions: gtk::Box,
    project: gtk::DropDown,
    repository: gtk::DropDown,
    commit: gtk::Entry,
    branch: gtk::Entry,
    follow_up: gtk::DropDown,
    error: gtk::Label,
}

struct Inner {
    ctx: UiContext,
    root: gtk::Paned,
    list: Rc<MasterList<EntryRow>>,
    new_button: gtk::Button,
    tag_filter: gtk::DropDown,
    follow_filter: gtk::DropDown,
    pages: gtk::Stack,
    reader: Reader,
    editor: Editor,
    edit_button: gtk::Button,
    delete_button: gtk::Button,
    save_button: gtk::Button,
    cancel_button: gtk::Button,

    entries: RefCell<Vec<JournalEntry>>,
    known_tags: RefCell<Vec<TagCount>>,
    projects: RefCell<Vec<(ProjectId, String)>>,
    repositories: RefCell<Vec<(RepositoryId, String)>>,
    filter: RefCell<Filter>,
    selected: Cell<Option<JournalEntryId>>,
    session: RefCell<Option<Session>>,
    /// Set while code, not the person, changes a control.
    updating: Cell<bool>,
    generation: Cell<u64>,
    /// Bumped whenever the decisions shown under the reader are asked for
    /// again, so a slow answer for an earlier entry is dropped.
    mention_generation: Cell<u64>,
    /// How a link to a decision is followed; set by the window.
    navigate: Callback<SearchTarget>,
    /// A note the explorer asked to write, waiting for the lists the editor
    /// needs to finish loading.
    pending_note: RefCell<Option<EntryInput>>,
}

/// The Journal section.
#[derive(Clone)]
pub struct JournalView {
    inner: Rc<Inner>,
}

pub(super) fn label(css: &[&str]) -> gtk::Label {
    gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        // Not selectable: a selectable label takes the initial keyboard focus
        // and highlights itself. The entry body below stays selectable.
        .selectable(false)
        .css_classes(css.iter().map(|c| (*c).to_owned()).collect::<Vec<_>>())
        .build()
}

pub(super) fn field(text: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(3)
        .build();
    row.append(
        &gtk::Label::builder()
            .label(text)
            .xalign(0.0)
            .css_classes(["dim-label", "caption"])
            .build(),
    );
    row.append(widget);
    row
}

pub(super) fn dropdown(options: &[&str]) -> gtk::DropDown {
    gtk::DropDown::from_strings(options)
}

pub(super) fn set_options(dropdown: &gtk::DropDown, options: &[String]) {
    let refs: Vec<&str> = options.iter().map(String::as_str).collect();
    dropdown.set_model(Some(&gtk::StringList::new(&refs)));
}

pub(super) fn scrolled(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(child)
        .build()
}

impl Reader {
    fn new(ctx: &UiContext) -> Self {
        let banner = ctx.banner().clone();
        let body = MarkdownView::new(Rc::new(move |url| {
            banner.show_error(&format!(
                "Couldn’t open a web browser. The address is {url}."
            ));
        }));
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        let title = label(&["dl-detail-title"]);
        let meta = label(&["dl-meta"]);
        let tags = label(&["dl-meta"]);
        root.append(&title);
        root.append(&meta);
        root.append(&tags);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let paper = scrolled(body.widget());
        paper.add_css_class("dl-paper");
        root.append(&paper);
        let mention_heading = label(&["dim-label", "caption"]);
        let mention_links = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .build();
        let mentions = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .visible(false)
            .build();
        mentions.append(&mention_heading);
        mentions.append(&mention_links);
        root.append(&mentions);
        let actions = NextActionsPanel::new(ctx);
        root.append(&compact(&actions));
        Self {
            root,
            title,
            meta,
            tags,
            body,
            mentions,
            mention_links,
            mention_heading,
            actions,
        }
    }
}

impl Editor {
    #[allow(clippy::too_many_lines)] // building widgets reads best in one place
    fn new(ctx: &UiContext) -> Self {
        let banner = ctx.banner().clone();
        let preview = MarkdownView::new(Rc::new(move |url| {
            banner.show_error(&format!(
                "Couldn’t open a web browser. The address is {url}."
            ));
        }));
        let title = gtk::Entry::builder()
            .placeholder_text("What is this about?")
            .max_length(200)
            .build();
        let body = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .accepts_tab(false)
            .left_margin(6)
            .right_margin(6)
            .top_margin(6)
            .bottom_margin(6)
            .monospace(true)
            .build();
        body.update_property(&[gtk::accessible::Property::Label(
            "Entry text, written in Markdown",
        )]);
        let body_pages = gtk::Stack::builder().vexpand(true).build();
        body_pages.add_named(&scrolled(&body), Some("edit"));
        body_pages.add_named(&scrolled(preview.widget()), Some("preview"));

        let preview_toggle = gtk::ToggleButton::builder()
            .label("Preview")
            .tooltip_text("Show how the entry will look")
            .halign(gtk::Align::End)
            .build();
        let tags = gtk::Entry::builder()
            .placeholder_text("rust, bug-fix, design")
            .build();
        let suggestions = gtk::Box::builder().spacing(4).build();
        let commit = gtk::Entry::builder()
            .placeholder_text("abc1234 (7–64 hex characters)")
            .build();
        let branch = gtk::Entry::builder().placeholder_text("main").build();

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .build();
        root.append(&field("Title", &title));
        let body_header = gtk::Box::builder().spacing(8).build();
        body_header.append(
            &gtk::Label::builder()
                .label("Entry (Markdown)")
                .xalign(0.0)
                .hexpand(true)
                .css_classes(["dim-label", "caption"])
                .build(),
        );
        body_header.append(&preview_toggle);
        root.append(&body_header);
        root.append(&body_pages);
        let tag_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .build();
        tag_box.append(&tags);
        tag_box.append(&suggestions);
        root.append(&field("Tags (separate with commas)", &tag_box));

        let project = dropdown(&["No project"]);
        let repository = dropdown(&["No repository"]);
        let follow_up = dropdown(&["No follow-up", "Follow-up open", "Follow-up done"]);
        let links = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .min_children_per_line(1)
            .max_children_per_line(3)
            .row_spacing(6)
            .column_spacing(10)
            .homogeneous(true)
            .build();
        for child in [
            field("Project", &project),
            field("Repository", &repository),
            field("Follow-up", &follow_up),
            field("Branch", &branch),
            field("Commit", &commit),
        ] {
            links.append(&child);
        }
        root.append(&links);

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
            body,
            preview,
            body_pages,
            preview_toggle,
            tags,
            suggestions,
            project,
            repository,
            commit,
            branch,
            follow_up,
            error,
        }
    }

    fn body_text(&self) -> String {
        let buffer = self.body.buffer();
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .to_string()
    }

    fn show_error(&self, message: Option<&str>) {
        self.error.set_text(message.unwrap_or(""));
        self.error.set_visible(message.is_some());
    }
}

/// The right-hand stack: nothing selected, reading, editing. It sizes to the
/// page being shown rather than the widest page (the editor).
fn detail_pages(
    reader: &Reader,
    editor: &Editor,
    read_bar: &ActionBar,
    edit_bar: &ActionBar,
) -> gtk::Stack {
    let pages = gtk::Stack::builder()
        .hexpand(true)
        .vexpand(true)
        .hhomogeneous(false)
        .build();
    pages.add_named(
        &status_page(
            first_available(&["document-edit-symbolic", "text-editor-symbolic"]),
            "No entry selected",
            "Select an entry to read it, or use New Entry.",
            None,
        ),
        Some("empty"),
    );
    pages.add_named(&page_with_actions(&reader.root, read_bar), Some("view"));
    pages.add_named(&page_with_actions(&editor.root, edit_bar), Some("edit"));
    pages.set_visible_child_name("empty");
    pages
}

impl JournalView {
    pub fn new(ctx: &UiContext) -> Self {
        let list = MasterList::new(MasterListConfig {
            row: entry_row,
            search_text: entry_search_text,
            search_placeholder: "Search entries",
            empty_icon: "document-edit-symbolic",
            empty_title: "No entries to show",
            empty_description: "Use New Entry to record what you did, found or decided. If filters are set, loosen them.",
        });
        let new_button = gtk::Button::builder()
            .label("New Entry")
            .css_classes(["suggested-action"])
            .tooltip_text("Write a new journal entry")
            .build();
        let tag_filter = dropdown(&["Any tag"]);
        tag_filter.update_property(&[gtk::accessible::Property::Label("Filter by tag")]);
        let follow_filter = dropdown(&["Any follow-up", "Follow-up open", "Follow-up done"]);
        follow_filter.update_property(&[gtk::accessible::Property::Label(
            "Filter by follow-up status",
        )]);

        // The new button sits beside the search box, the filters under it.
        list.toolbar().append(&new_button);
        list.add_secondary(&tag_filter);
        list.add_secondary(&follow_filter);
        let left = list.widget().clone();

        let reader = Reader::new(ctx);
        let editor = Editor::new(ctx);
        let edit_button = gtk::Button::with_label("Edit");
        let delete_button = delete_button("Delete this entry");
        let save_button = gtk::Button::builder()
            .label("Save")
            .tooltip_text("Save (Ctrl+S)")
            .build();
        let cancel_button = gtk::Button::with_label("Cancel");

        let read_bar = ActionBar::new(
            "Journal entry",
            &[
                (&edit_button, Role::Secondary),
                (&delete_button, Role::Destructive),
            ],
        );
        let edit_bar = ActionBar::new(
            "Editing entry",
            &[
                (&cancel_button, Role::Secondary),
                (&save_button, Role::Primary),
            ],
        );
        let pages = detail_pages(&reader, &editor, &read_bar, &edit_bar);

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
            tag_filter,
            follow_filter,
            pages,
            reader,
            editor,
            edit_button,
            delete_button,
            save_button,
            cancel_button,
            entries: RefCell::new(Vec::new()),
            known_tags: RefCell::new(Vec::new()),
            projects: RefCell::new(Vec::new()),
            repositories: RefCell::new(Vec::new()),
            filter: RefCell::new(Filter::default()),
            selected: Cell::new(None),
            session: RefCell::new(None),
            updating: Cell::new(false),
            generation: Cell::new(0),
            mention_generation: Cell::new(0),
            navigate: RefCell::new(None),
            pending_note: RefCell::new(None),
        });
        Self::wire(&inner);
        Self { inner }
    }

    #[must_use]
    pub fn widget(&self) -> &gtk::Paned {
        &self.inner.root
    }

    /// Re-reads the entries. Does nothing while an entry is being edited, so
    /// that entering the section never discards what was typed.
    pub fn reload(&self) {
        self.inner.reload();
    }

    /// Selects an entry for a search result. Returns `false`, changing
    /// nothing, while another entry is being edited.
    pub fn focus(&self, id: JournalEntryId) -> bool {
        self.inner.focus_entry(id)
    }

    /// Sets how a link to a decision is followed.
    pub fn connect_navigate(&self, navigate: Rc<dyn Fn(SearchTarget)>) {
        *self.inner.navigate.borrow_mut() = Some(navigate);
    }

    /// Opens the editor on a new entry that starts with `prefill`, once the
    /// lists it needs are loaded. Returns `false`, changing nothing, while
    /// another entry is being edited.
    pub fn start_note(&self, prefill: EntryInput) -> bool {
        self.inner.start_note(prefill)
    }

    fn wire(this: &Rc<Inner>) {
        this.list.connect_retry({
            let this = Rc::clone(this);
            move || this.reload()
        });
        this.list.connect_selection_changed({
            let this = Rc::clone(this);
            move |row| this.on_selection(row.map(|row| row.entry.id))
        });
        this.new_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.begin_edit(None)
        });
        for dropdown in [&this.tag_filter, &this.follow_filter] {
            dropdown.connect_selected_notify({
                let this = Rc::clone(this);
                move |_| this.on_filters_changed()
            });
        }
        this.edit_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| {
                let entry = this
                    .selected
                    .get()
                    .and_then(|id| this.entries.borrow().iter().find(|e| e.id == id).cloned());
                if let Some(entry) = entry {
                    this.begin_edit(Some(&entry));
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
                if toggle.is_active() {
                    this.editor.preview.set_markdown(&this.editor.body_text());
                    this.editor.body_pages.set_visible_child_name("preview");
                } else {
                    this.editor.body_pages.set_visible_child_name("edit");
                }
            }
        });
        this.editor.tags.connect_changed({
            let this = Rc::clone(this);
            move |_| this.update_suggestions()
        });
        // A message about what was typed is stale as soon as anything changes.
        for entry in [
            &this.editor.title,
            &this.editor.tags,
            &this.editor.commit,
            &this.editor.branch,
        ] {
            entry.connect_changed({
                let this = Rc::clone(this);
                move |_| this.editor.show_error(None)
            });
        }
        this.editor.body.buffer().connect_changed({
            let this = Rc::clone(this);
            move |_| this.editor.show_error(None)
        });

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

/// A detail page: the action band across the top, the content under it.
pub(super) fn page_with_actions(content: &impl IsA<gtk::Widget>, bar: &ActionBar) -> gtk::Box {
    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    page.append(bar.widget());
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .vexpand(true)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(14)
        .margin_end(14)
        .build();
    content.set_vexpand(true);
    body.append(content);
    page.append(&body);
    page
}

impl Inner {
    fn editing(&self) -> bool {
        self.session.borrow().is_some()
    }

    /// Selects `id` for a search result: clears every filter and the search
    /// box so nothing hides it. Refused while an entry is being edited.
    fn focus_entry(self: &Rc<Self>, id: JournalEntryId) -> bool {
        if self.editing() {
            return false;
        }
        self.list.clear_search();
        self.list.reveal_selection_on_next_load();
        self.updating.set(true);
        self.tag_filter.set_selected(0);
        self.follow_filter.set_selected(0);
        self.updating.set(false);
        *self.filter.borrow_mut() = Filter::default();
        self.selected.set(Some(id));
        self.reload();
        true
    }

    /// Writes a new entry that starts with `prefill`. The editor needs the
    /// project and repository lists, which are read by a load, so the editor
    /// opens when that load arrives.
    fn start_note(self: &Rc<Self>, prefill: EntryInput) -> bool {
        if self.editing() {
            return false;
        }
        *self.pending_note.borrow_mut() = Some(prefill);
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
                    entries: services.journal.list()?,
                    tags: services.journal.tags()?,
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
                        this.pending_note.borrow_mut().take();
                        this.list.show_error(&user_message(&error));
                    }
                }
            },
        );
    }

    fn apply_loaded(self: &Rc<Self>, loaded: Loaded) {
        *self.entries.borrow_mut() = loaded.entries;
        *self.known_tags.borrow_mut() = loaded.tags;
        *self.projects.borrow_mut() = loaded.projects;
        *self.repositories.borrow_mut() = loaded.repositories;
        self.refresh_tag_filter();
        self.render_list();
        let prefill = self.pending_note.borrow_mut().take();
        if let Some(prefill) = prefill {
            self.open_editor(None, &prefill);
        }
    }

    /// Rebuilds the tag filter, keeping the chosen tag if it still exists.
    fn refresh_tag_filter(&self) {
        let known = self.known_tags.borrow();
        let mut filter = self.filter.borrow_mut();
        if filter
            .tag
            .as_ref()
            .is_some_and(|chosen| !known.iter().any(|c| &c.tag == chosen))
        {
            filter.tag = None;
        }
        let mut options = vec!["Any tag".to_owned()];
        options.extend(known.iter().map(|c| format!("#{} ({})", c.tag, c.entries)));
        self.updating.set(true);
        set_options(&self.tag_filter, &options);
        let position = filter
            .tag
            .as_ref()
            .and_then(|chosen| known.iter().position(|c| &c.tag == chosen))
            .map_or(0, |i| i + 1);
        self.tag_filter
            .set_selected(u32::try_from(position).unwrap_or(0));
        self.updating.set(false);
    }

    fn on_filters_changed(self: &Rc<Self>) {
        if self.updating.get() {
            return;
        }
        let tag = match self.tag_filter.selected() {
            0 => None,
            n => self
                .known_tags
                .borrow()
                .get(usize::try_from(n - 1).unwrap_or(usize::MAX))
                .map(|c| c.tag.clone()),
        };
        let follow_up = match self.follow_filter.selected() {
            1 => FollowUpFilter::Open,
            2 => FollowUpFilter::Done,
            _ => FollowUpFilter::Any,
        };
        *self.filter.borrow_mut() = Filter { tag, follow_up };
        self.render_list();
    }

    fn render_list(self: &Rc<Self>) {
        let rows: Vec<EntryRow> = {
            let filter = self.filter.borrow();
            self.entries
                .borrow()
                .iter()
                .filter(|entry| filter.matches(entry))
                .map(|entry| EntryRow {
                    subtitle: journal::row_subtitle(entry, &format::timestamp),
                    entry: entry.clone(),
                })
                .collect()
        };
        let wanted = self.selected.get();
        let reselected = self
            .list
            .set_items(rows, |row| Some(row.entry.id) == wanted);
        if let (true, Some(id)) = (reselected, wanted) {
            self.show_entry_by_id(id);
        } else {
            self.selected.set(None);
            self.pages.set_visible_child_name("empty");
        }
    }

    // --------------------------------------------------------- reading

    fn on_selection(self: &Rc<Self>, id: Option<JournalEntryId>) {
        if self.editing() {
            return;
        }
        self.selected.set(id);
        match id {
            Some(id) => self.show_entry_by_id(id),
            None => self.pages.set_visible_child_name("empty"),
        }
    }

    fn show_entry_by_id(self: &Rc<Self>, id: JournalEntryId) {
        let entry = self.entries.borrow().iter().find(|e| e.id == id).cloned();
        match entry {
            Some(entry) => self.show_entry(&entry),
            None => self.pages.set_visible_child_name("empty"),
        }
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

    fn show_entry(self: &Rc<Self>, entry: &JournalEntry) {
        let project = entry.project.map(|id| self.project_name(id));
        let repository = entry.repository.map(|id| self.repository_name(id));
        self.reader.title.set_text(entry.title.as_str());
        self.reader.meta.set_text(
            &journal::meta_lines(
                entry,
                project.as_deref(),
                repository.as_deref(),
                &format::timestamp,
            )
            .join("\n"),
        );
        let tags: Vec<String> = entry.tags.iter().map(|t| format!("#{t}")).collect();
        self.reader.tags.set_text(&tags.join("  "));
        self.reader.tags.set_visible(!tags.is_empty());
        self.reader.body.set_markdown(&entry.body);
        self.reader.actions.show(PanelContext {
            scope: ActionScope::JournalEntry(entry.id),
            links: NextActionInput {
                project: entry.project,
                repository: entry.repository,
                journal_entry: Some(entry.id),
                ..NextActionInput::default()
            },
        });
        self.load_mentions(entry.id);
        self.pages.set_visible_child_name("view");
    }

    /// Shows which decisions list `id` among their related entries. The
    /// list stays hidden until there is at least one.
    fn load_mentions(self: &Rc<Self>, id: JournalEntryId) {
        let generation = self.mention_generation.get() + 1;
        self.mention_generation.set(generation);
        self.reader.mentions.set_visible(false);

        let this = Rc::clone(self);
        self.ctx.call(
            move |services| services.decisions.mentioning_entry(id),
            move |result| {
                if this.mention_generation.get() != generation {
                    return;
                }
                // A failed lookup only means the extra list is missing; the
                // entry itself is already on screen.
                match result {
                    Ok(decisions) => this.show_mentions(&decisions),
                    Err(error) => tracing::warn!(%error, "could not look up decisions"),
                }
            },
        );
    }

    fn show_mentions(self: &Rc<Self>, decisions: &[DecisionSummary]) {
        let reader = &self.reader;
        while let Some(child) = reader.mention_links.first_child() {
            reader.mention_links.remove(&child);
        }
        reader.mentions.set_visible(!decisions.is_empty());
        if decisions.is_empty() {
            return;
        }
        reader
            .mention_heading
            .set_text(&links::mentions_heading(decisions.len()));
        for decision in decisions {
            let (title, detail) =
                links::decision_mention(decision, &self.project_name(decision.project));
            let button = gtk::Button::builder()
                .label(format!("{title}  ({detail})"))
                .css_classes(["flat"])
                .halign(gtk::Align::Start)
                .tooltip_text("Open this decision")
                .build();
            button.connect_clicked({
                let this = Rc::clone(self);
                let target = SearchTarget::Decision(decision.id);
                move |_| {
                    let navigate = this.navigate.borrow().clone();
                    if let Some(navigate) = navigate {
                        navigate(target);
                    }
                }
            });
            reader.mention_links.append(&button);
        }
    }

    // --------------------------------------------------------- editing

    /// Lists open for choosing: `None` first, then every project/repository.
    fn fill_association_menus(&self, project: Option<ProjectId>, repository: Option<RepositoryId>) {
        let mut projects = vec!["No project".to_owned()];
        projects.extend(self.projects.borrow().iter().map(|(_, name)| name.clone()));
        let mut repositories = vec!["No repository".to_owned()];
        repositories.extend(
            self.repositories
                .borrow()
                .iter()
                .map(|(_, name)| name.clone()),
        );
        set_options(&self.editor.project, &projects);
        set_options(&self.editor.repository, &repositories);
        let project_index = project
            .and_then(|id| self.projects.borrow().iter().position(|(p, _)| *p == id))
            .map_or(0, |i| i + 1);
        let repository_index = repository
            .and_then(|id| {
                self.repositories
                    .borrow()
                    .iter()
                    .position(|(r, _)| *r == id)
            })
            .map_or(0, |i| i + 1);
        self.editor
            .project
            .set_selected(u32::try_from(project_index).unwrap_or(0));
        self.editor
            .repository
            .set_selected(u32::try_from(repository_index).unwrap_or(0));
    }

    /// What the editor holds now, as input for the service.
    fn read_input(&self) -> EntryInput {
        let editor = &self.editor;
        let project = match editor.project.selected() {
            0 => None,
            n => self
                .projects
                .borrow()
                .get(usize::try_from(n - 1).unwrap_or(usize::MAX))
                .map(|(id, _)| *id),
        };
        let repository = match editor.repository.selected() {
            0 => None,
            n => self
                .repositories
                .borrow()
                .get(usize::try_from(n - 1).unwrap_or(usize::MAX))
                .map(|(id, _)| *id),
        };
        let follow_up = FOLLOW_UP_CHOICES
            .get(usize::try_from(editor.follow_up.selected()).unwrap_or(usize::MAX))
            .copied()
            .unwrap_or_default();
        let text = |entry: &gtk::Entry| {
            let value = entry.text().trim().to_owned();
            (!value.is_empty()).then_some(value)
        };
        EntryInput {
            title: editor.title.text().to_string(),
            body: editor.body_text(),
            project,
            repository,
            commit: text(&editor.commit),
            branch: text(&editor.branch),
            tags: journal::split_tags(&editor.tags.text()),
            follow_up,
        }
    }

    fn begin_edit(self: &Rc<Self>, entry: Option<&JournalEntry>) {
        let input = entry.map(JournalEntry::to_input).unwrap_or_default();
        self.open_editor(entry.map(|e| e.id), &input);
    }

    /// Opens the editor holding `input`: for entry `id`, or a new entry.
    fn open_editor(self: &Rc<Self>, id: Option<JournalEntryId>, input: &EntryInput) {
        let editor = &self.editor;
        self.updating.set(true);
        editor.title.set_text(&input.title);
        editor.body.buffer().set_text(&input.body);
        editor.tags.set_text(
            &input
                .tags
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", "),
        );
        editor
            .commit
            .set_text(input.commit.as_deref().unwrap_or(""));
        editor
            .branch
            .set_text(input.branch.as_deref().unwrap_or(""));
        self.fill_association_menus(input.project, input.repository);
        let follow_index = FOLLOW_UP_CHOICES
            .iter()
            .position(|status| *status == input.follow_up)
            .unwrap_or(0);
        editor
            .follow_up
            .set_selected(u32::try_from(follow_index).unwrap_or(0));
        editor.preview_toggle.set_active(false);
        editor.body_pages.set_visible_child_name("edit");
        editor.show_error(None);
        self.updating.set(false);

        // What the editor holds, as the service will see it, is the baseline
        // for "did anything change".
        let original = self.read_input();
        *self.session.borrow_mut() = Some(Session { id, original });
        self.set_browsing_enabled(false);
        self.update_suggestions();
        self.pages.set_visible_child_name("edit");
        editor.title.grab_focus();
    }

    /// While an entry is open for editing, nothing else can be selected, so
    /// typed text is never lost by a stray click.
    fn set_browsing_enabled(&self, enabled: bool) {
        self.list.widget().set_sensitive(enabled);
        self.new_button.set_sensitive(enabled);
        self.tag_filter.set_sensitive(enabled);
        self.follow_filter.set_sensitive(enabled);
    }

    fn end_edit(self: &Rc<Self>) {
        *self.session.borrow_mut() = None;
        self.set_browsing_enabled(true);
        match self.selected.get() {
            Some(id) => self.show_entry_by_id(id),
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
            .detail("What you typed in this entry has not been saved.")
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
                Some(id) => services.journal.update(id, &input),
                None => services.journal.create(&input),
            },
            move |result| {
                this.save_button.set_sensitive(true);
                match result {
                    Ok(entry) => {
                        this.selected.set(Some(entry.id));
                        *this.session.borrow_mut() = None;
                        this.set_browsing_enabled(true);
                        this.ctx.banner().show_info("Entry saved.");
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
        let Some(entry) = self
            .selected
            .get()
            .and_then(|id| self.entries.borrow().iter().find(|e| e.id == id).cloned())
        else {
            return;
        };
        let dialog = gtk::AlertDialog::builder()
            .message("Delete this entry?")
            .detail(format!(
                "“{}” will be deleted. This cannot be undone.",
                entry.title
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
                    this.delete(entry.id);
                }
            },
        );
    }

    fn delete(self: &Rc<Self>, id: JournalEntryId) {
        let this = Rc::clone(self);
        self.ctx.call(
            move |services| services.journal.delete(id),
            move |result| match result {
                Ok(()) => {
                    this.selected.set(None);
                    this.ctx.banner().show_info("Entry deleted.");
                    this.reload();
                }
                Err(error) => this.ctx.banner().show_error(&user_message(&error)),
            },
        );
    }

    // ----------------------------------------------------- tag choices

    /// Offers existing tags that match what is being typed.
    fn update_suggestions(self: &Rc<Self>) {
        let bar = &self.editor.suggestions;
        while let Some(child) = bar.first_child() {
            bar.remove(&child);
        }
        let typed = self.editor.tags.text().to_string();
        let suggestions = journal::suggest_tags(&typed, &self.known_tags.borrow(), MAX_SUGGESTIONS);
        for tag in suggestions {
            let button = gtk::Button::builder()
                .label(format!("#{tag}"))
                .css_classes(["flat", "caption"])
                .tooltip_text(format!("Add the tag “{tag}”"))
                .build();
            button.connect_clicked({
                let this = Rc::clone(self);
                move |_| {
                    let typed = this.editor.tags.text().to_string();
                    let completed = journal::complete_tag(&typed, &tag);
                    this.editor.tags.set_text(&completed);
                    this.editor.tags.grab_focus();
                    this.editor.tags.set_position(-1);
                }
            });
            bar.append(&button);
        }
    }
}
