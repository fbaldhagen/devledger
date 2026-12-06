//! The Git Explorer view: wires the sidebar, commit graph and details pane to
//! the history service.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use devledger_application::history::PageSizer;
use devledger_application::ports::{HistorySelection, ParentChoice};
use devledger_application::status::CheckoutObservation;
use devledger_domain::git::{CommitId, GitRef, HeadState, RefKind, WorkingTreeChanges};
use devledger_domain::journal::{EntryInput, JournalEntryId};
use devledger_domain::repositories::{LocalCheckout, LocalCheckoutId};
use gtk4 as gtk;
use gtk4::prelude::*;

use super::text::{SidebarItem, ref_subtitle, working_tree_summary};
use super::{CommitList, Decoration, DetailsPane, FileTarget};
use crate::components::{MasterList, MasterListConfig, RowContent, status_page};
use crate::context::UiContext;
use crate::errors::user_message;
use crate::links;
use crate::status_text::problem_message;
use crate::text::count;

/// A checkout the user can open in the explorer.
struct Choice {
    checkout: LocalCheckout,
    label: String,
}

/// What was loaded for the open repository.
struct Repo {
    checkout: LocalCheckout,
    changes: WorkingTreeChanges,
}

/// A function the window hands to a view, filled in after construction.
type Callback<T> = RefCell<Option<Rc<dyn Fn(T)>>>;

pub struct ExplorerView {
    root: gtk::Stack,
    inner: Rc<Inner>,
}

struct Inner {
    ctx: UiContext,
    stack: gtk::Stack,
    picker: gtk::DropDown,
    picker_model: gtk::StringList,
    updating_picker: Cell<bool>,
    choices: RefCell<Vec<Choice>>,
    wanted: Cell<Option<LocalCheckoutId>>,
    open_id: Cell<Option<LocalCheckoutId>>,
    sidebar: Rc<MasterList<SidebarItem>>,
    history_title: gtk::Label,
    commits: CommitList,
    status: gtk::Label,
    details: Rc<DetailsPane>,
    repo: RefCell<Option<Repo>>,
    selection: RefCell<HistorySelection>,
    sizer: Cell<PageSizer>,
    loading: Cell<bool>,
    has_more: Cell<bool>,
    repo_generation: Cell<u64>,
    history_generation: Cell<u64>,
    detail_generation: Cell<u64>,
    diff_generation: Cell<u64>,
    current_commit: RefCell<Option<CommitId>>,
    /// How a note is opened, and how a new one is started; set by the window.
    open_note: Callback<JournalEntryId>,
    new_note: Callback<EntryInput>,
}

impl ExplorerView {
    #[allow(clippy::too_many_lines)] // constructing a widget tree is a flat list of builders
    pub fn new(ctx: &UiContext) -> Self {
        // Branch names often share a long prefix and differ at the end, so the
        // middle is elided to keep both ends readable.
        let sidebar = MasterList::with_title_ellipsis(
            MasterListConfig {
                row: sidebar_row,
                search_text: sidebar_search,
                search_placeholder: "Filter branches and tags",
                empty_icon: "view-list-symbolic",
                empty_title: "No branches yet",
                empty_description: "This repository has no commits.",
            },
            gtk::pango::EllipsizeMode::Middle,
        );
        let picker_model = gtk::StringList::new(&[]);
        let picker = gtk::DropDown::builder()
            .model(&picker_model)
            .hexpand(true)
            .build();
        picker.update_property(&[gtk::accessible::Property::Label("Repository checkout")]);
        let refresh = gtk::Button::builder()
            .label("Refresh")
            .tooltip_text("Read the repository again")
            .build();

        let toolbar = gtk::Box::builder()
            .spacing(8)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(10)
            .margin_end(10)
            .build();
        toolbar.append(
            &gtk::Label::builder()
                .label("Repository")
                .css_classes(["dim-label"])
                .build(),
        );
        toolbar.append(&picker);
        toolbar.append(&refresh);

        let commits = CommitList::new();
        let history_title = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["heading"])
            .margin_start(10)
            .margin_top(6)
            .margin_bottom(4)
            .build();
        let status = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["dim-label", "caption"])
            .margin_start(10)
            .margin_top(4)
            .margin_bottom(4)
            .build();
        let history = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        history.append(&history_title);
        history.append(commits.widget());
        history.append(&status);

        let details = DetailsPane::new();
        let inner_split = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .start_child(&history)
            .end_child(details.widget())
            .position(660)
            .resize_start_child(true)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .build();
        let outer_split = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .start_child(sidebar.widget())
            .end_child(&inner_split)
            .position(240)
            .resize_start_child(false)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .build();

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        content.append(&toolbar);
        content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        content.append(&outer_split);

        let stack = gtk::Stack::builder().hexpand(true).vexpand(true).build();
        stack.add_named(&content, Some("content"));
        stack.add_named(
            &status_page(
                "view-list-symbolic",
                "No repositories to explore",
                "Register a repository in the Repositories section (Add Folder or Scan), then open it here.",
                None,
            ),
            Some("empty"),
        );
        stack.set_visible_child_name("empty");

        let inner = Rc::new(Inner {
            ctx: ctx.clone(),
            stack: stack.clone(),
            picker,
            picker_model,
            updating_picker: Cell::new(false),
            choices: RefCell::new(Vec::new()),
            wanted: Cell::new(None),
            open_id: Cell::new(None),
            sidebar,
            history_title,
            commits,
            status,
            details,
            repo: RefCell::new(None),
            selection: RefCell::new(HistorySelection::AllRefs { include_head: true }),
            sizer: Cell::new(PageSizer::new()),
            loading: Cell::new(false),
            has_more: Cell::new(false),
            repo_generation: Cell::new(0),
            history_generation: Cell::new(0),
            detail_generation: Cell::new(0),
            diff_generation: Cell::new(0),
            current_commit: RefCell::new(None),
            open_note: RefCell::new(None),
            new_note: RefCell::new(None),
        });
        Inner::wire(&inner, &refresh);
        Self { root: stack, inner }
    }

    #[must_use]
    pub fn widget(&self) -> &gtk::Stack {
        &self.root
    }

    /// The next time the explorer is shown, open this checkout.
    pub fn prefer_checkout(&self, id: LocalCheckoutId) {
        self.inner.wanted.set(Some(id));
    }

    /// Sets what happens when a note about a commit is opened, and when the
    /// person asks to write a new one.
    pub fn connect_notes(
        &self,
        open_note: Rc<dyn Fn(JournalEntryId)>,
        new_note: Rc<dyn Fn(EntryInput)>,
    ) {
        *self.inner.open_note.borrow_mut() = Some(open_note);
        *self.inner.new_note.borrow_mut() = Some(new_note);
    }

    /// Refreshes the list of checkouts; keeps the open repository's graph.
    pub fn reload(&self) {
        self.inner.reload_choices(false);
    }

    /// Reads the open repository again from scratch.
    pub fn refresh(&self) {
        self.inner.reload_choices(true);
    }
}

fn sidebar_row(item: &SidebarItem) -> RowContent {
    match item {
        SidebarItem::AllBranches => RowContent {
            title: "All branches".to_owned(),
            subtitle: "Every branch and tag".to_owned(),
            dimmed: false,
        },
        SidebarItem::LocalChanges { summary } => RowContent {
            title: "Local changes".to_owned(),
            subtitle: summary.clone(),
            dimmed: false,
        },
        SidebarItem::Ref(reference) => RowContent {
            title: reference.short_name().to_owned(),
            subtitle: ref_subtitle(reference),
            dimmed: false,
        },
    }
}

fn sidebar_search(item: &SidebarItem) -> String {
    let row = sidebar_row(item);
    format!("{} {}", row.title, row.subtitle).to_lowercase()
}

impl Inner {
    fn wire(this: &Rc<Self>, refresh: &gtk::Button) {
        refresh.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.reload_choices(true)
        });
        this.picker.connect_selected_notify({
            let this = Rc::clone(this);
            move |_| {
                if !this.updating_picker.get() {
                    this.open_selected_choice();
                }
            }
        });
        this.sidebar.connect_retry({
            let this = Rc::clone(this);
            move || this.open_selected_choice()
        });
        this.sidebar.connect_selection_changed({
            let this = Rc::clone(this);
            move |item| {
                if let Some(item) = item {
                    this.activate(item.clone());
                }
            }
        });
        this.commits.connect_selected({
            let this = Rc::clone(this);
            move |_| this.on_commit_selected()
        });
        this.commits.connect_near_end({
            let this = Rc::clone(this);
            move || this.load_page()
        });
        this.details.connect_parent({
            let this = Rc::clone(this);
            move |id| {
                if !this.commits.select_id(&id) {
                    this.ctx.banner().show_info(
                        "That commit is older than the history loaded so far. Scroll down to load more.",
                    );
                }
            }
        });
        this.details.connect_compare({
            let this = Rc::clone(this);
            move |index| {
                let id = this.current_commit.borrow().clone();
                if let Some(id) = id {
                    this.load_commit(&id, index);
                }
            }
        });
        this.details.connect_file({
            let this = Rc::clone(this);
            move |target| this.load_diff(target)
        });
        this.details.connect_new_note({
            let this = Rc::clone(this);
            move |()| this.start_note()
        });
        this.details.connect_open_note({
            let this = Rc::clone(this);
            move |id| {
                let open = this.open_note.borrow().clone();
                if let Some(open) = open {
                    open(id);
                }
            }
        });
    }

    // ------------------------------------------------- checkout list

    fn reload_choices(self: &Rc<Self>, force: bool) {
        let this = Rc::clone(self);
        self.ctx.call(
            |services| -> devledger_application::ApplicationResult<Vec<Choice>> {
                let names: HashMap<_, _> = services
                    .repositories
                    .list_repositories()?
                    .into_iter()
                    .map(|r| (r.id, r.name.to_string()))
                    .collect();
                let mut choices: Vec<Choice> = services
                    .repositories
                    .list_checkouts()?
                    .into_iter()
                    .map(|checkout| {
                        let name = checkout
                            .repository_id
                            .and_then(|id| names.get(&id).cloned())
                            .or_else(|| checkout.display_name.clone());
                        let path = checkout.path.to_string_lossy().into_owned();
                        let label =
                            name.map_or_else(|| path.clone(), |name| format!("{name} — {path}"));
                        Choice { checkout, label }
                    })
                    .collect();
                choices.sort_by_key(|c| c.label.to_lowercase());
                Ok(choices)
            },
            move |result| match result {
                Ok(choices) => this.apply_choices(choices, force),
                Err(error) => this.ctx.banner().show_error(&user_message(&error)),
            },
        );
    }

    fn apply_choices(self: &Rc<Self>, choices: Vec<Choice>, force: bool) {
        if choices.is_empty() {
            *self.choices.borrow_mut() = choices;
            self.open_id.set(None);
            self.stack.set_visible_child_name("empty");
            return;
        }

        let target_id = self.wanted.take().or(self.open_id.get());
        let index = target_id
            .and_then(|id| choices.iter().position(|c| c.checkout.id == id))
            .unwrap_or(0);
        let chosen = choices[index].checkout.id;

        self.updating_picker.set(true);
        let labels: Vec<&str> = choices.iter().map(|c| c.label.as_str()).collect();
        self.picker_model
            .splice(0, self.picker_model.n_items(), &labels);
        self.picker.set_selected(u32::try_from(index).unwrap_or(0));
        self.updating_picker.set(false);
        *self.choices.borrow_mut() = choices;

        self.stack.set_visible_child_name("content");
        if force || self.open_id.get() != Some(chosen) {
            self.open_selected_choice();
        }
    }

    fn open_selected_choice(self: &Rc<Self>) {
        let index = self.picker.selected() as usize;
        let Some(checkout) = self.choices.borrow().get(index).map(|c| c.checkout.clone()) else {
            return;
        };
        self.open(checkout);
    }

    // ------------------------------------------------ open repository

    fn open(self: &Rc<Self>, checkout: LocalCheckout) {
        let generation = self.repo_generation.get() + 1;
        self.repo_generation.set(generation);
        self.open_id.set(Some(checkout.id));
        self.history_generation
            .set(self.history_generation.get() + 1);
        self.commits.clear();
        self.details.show_empty();
        self.history_title.set_text("");
        self.status.set_text("Reading repository…");
        self.loading.set(false);
        self.has_more.set(false);
        self.sidebar.show_loading_if_first_load();

        let this = Rc::clone(self);
        let for_task = checkout.clone();
        self.ctx.run(
            move |services| async move {
                let path = for_task.path.clone();
                let observed = services
                    .status
                    .observe(std::slice::from_ref(&for_task))
                    .await;
                let refs = services.history.refs(&path).await;
                let changes = services.history.working_tree(&path).await;
                (observed, refs, changes)
            },
            move |(observed, refs, changes)| {
                if this.repo_generation.get() != generation {
                    return;
                }
                this.finish_open(checkout, &observed, refs, changes);
            },
        );
    }

    fn finish_open(
        self: &Rc<Self>,
        checkout: LocalCheckout,
        observed: &[devledger_application::status::CheckoutStatus],
        refs: devledger_application::ApplicationResult<Vec<GitRef>>,
        changes: devledger_application::ApplicationResult<WorkingTreeChanges>,
    ) {
        let observation = observed.first().map(|status| &status.observation);
        let head_commit = match observation {
            Some(CheckoutObservation::Snapshot(snapshot)) => match &snapshot.head {
                HeadState::Branch { commit, .. } | HeadState::Detached { commit } => {
                    Some(commit.clone())
                }
                HeadState::Unborn { .. } => None,
            },
            Some(problem) => {
                let message = problem_message(problem).unwrap_or_default();
                self.status.set_text(&message);
                self.sidebar.show_error(&message);
                self.ctx.banner().show_error(&message);
                return;
            }
            None => return,
        };

        let refs = refs.unwrap_or_else(|error| {
            self.ctx.banner().show_error(&user_message(&error));
            Vec::new()
        });
        let changes = changes.unwrap_or_default();

        let mut items = vec![
            SidebarItem::AllBranches,
            SidebarItem::LocalChanges {
                summary: working_tree_summary(&changes),
            },
        ];
        items.extend(refs.iter().cloned().map(SidebarItem::Ref));
        self.sidebar.set_items(items, |_| false);

        self.commits
            .set_decorations(decorations(&refs), head_commit);
        *self.repo.borrow_mut() = Some(Repo { checkout, changes });
        self.activate(SidebarItem::AllBranches);
    }

    // ----------------------------------------------------- sidebar

    fn activate(self: &Rc<Self>, item: SidebarItem) {
        match item {
            SidebarItem::AllBranches => {
                self.start_history(
                    HistorySelection::AllRefs { include_head: true },
                    "All branches",
                );
            }
            SidebarItem::Ref(reference) => {
                let title = reference.short_name().to_owned();
                self.start_history(HistorySelection::Ref(reference.full_name), &title);
            }
            SidebarItem::LocalChanges { .. } => self.show_local_changes(),
        }
    }

    fn show_local_changes(&self) {
        *self.current_commit.borrow_mut() = None;
        self.detail_generation.set(self.detail_generation.get() + 1);
        if let Some(repo) = self.repo.borrow().as_ref() {
            self.details.show_local_changes(&repo.changes);
        }
    }

    // ----------------------------------------------------- history

    fn start_history(self: &Rc<Self>, selection: HistorySelection, title: &str) {
        self.history_generation
            .set(self.history_generation.get() + 1);
        *self.selection.borrow_mut() = selection;
        self.sizer.set(PageSizer::new());
        self.history_title.set_text(&format!("History · {title}"));
        self.commits.clear();
        self.details.show_empty();
        *self.current_commit.borrow_mut() = None;
        self.loading.set(false);
        self.has_more.set(true);
        self.status.set_text("Loading history…");
        self.load_page();
    }

    fn load_page(self: &Rc<Self>) {
        if self.loading.get() || !self.has_more.get() {
            return;
        }
        let Some(path) = self.repo.borrow().as_ref().map(|r| r.checkout.path.clone()) else {
            return;
        };
        self.loading.set(true);
        let generation = self.history_generation.get();
        let selection = self.selection.borrow().clone();
        let skip = self.commits.len();
        let limit = self.sizer.get().limit();
        let started = Instant::now();

        let this = Rc::clone(self);
        self.ctx.run(
            move |services| async move { services.history.page(&path, selection, skip, limit).await },
            move |result| {
                if this.history_generation.get() != generation {
                    return;
                }
                this.loading.set(false);
                match result {
                    Ok(page) => {
                        let mut sizer = this.sizer.get();
                        sizer.record(started.elapsed());
                        this.sizer.set(sizer);
                        this.has_more.set(page.has_more);
                        let first_page = skip == 0;
                        this.commits.append(page.commits, page.has_more);
                        this.update_status();
                        if first_page && this.commits.len() > 0 {
                            this.commits.select_first();
                            // Keyboard navigation works straight away, but never
                            // steal focus while another section is showing.
                            if this.stack.is_mapped() {
                                this.commits.grab_focus();
                            }
                        }
                    }
                    Err(error) => {
                        this.has_more.set(false);
                        this.status.set_text("Could not read history.");
                        this.ctx.banner().show_error(&user_message(&error));
                    }
                }
            },
        );
    }

    fn update_status(&self) {
        let loaded = u32::try_from(self.commits.len()).unwrap_or(u32::MAX);
        let tail = if self.has_more.get() {
            "scroll for more"
        } else {
            "end of history"
        };
        self.status
            .set_text(&format!("{} loaded · {tail}", count(loaded, "commit")));
    }

    // -------------------------------------------------- commit details

    fn on_commit_selected(self: &Rc<Self>) {
        if let Some(commit) = self.commits.selected_commit() {
            self.load_commit(&commit.id, 0);
        }
    }

    fn load_commit(self: &Rc<Self>, id: &CommitId, parent_index: usize) {
        let Some(path) = self.repo.borrow().as_ref().map(|r| r.checkout.path.clone()) else {
            return;
        };
        *self.current_commit.borrow_mut() = Some(id.clone());
        let generation = self.detail_generation.get() + 1;
        self.detail_generation.set(generation);

        let (this, id) = (Rc::clone(self), id.clone());
        let choice = if parent_index == 0 {
            ParentChoice::First
        } else {
            ParentChoice::Nth(parent_index)
        };
        self.ctx.run(
            move |services| async move { services.history.commit_details(&path, &id, choice).await },
            move |result| {
                if this.detail_generation.get() != generation {
                    return;
                }
                match result {
                    Ok(details) => {
                        this.details.show_commit(&details, parent_index);
                        this.load_notes(&details.id, generation);
                    }
                    Err(error) => this.ctx.banner().show_error(&user_message(&error)),
                }
            },
        );
    }

    /// Looks up the notes about the commit just shown. `generation` is the
    /// commit load's, so a slow answer for a commit no longer shown is dropped.
    fn load_notes(self: &Rc<Self>, id: &CommitId, generation: u64) {
        let repository = self
            .repo
            .borrow()
            .as_ref()
            .and_then(|repo| repo.checkout.repository_id);
        let (this, hash) = (Rc::clone(self), id.as_str().to_owned());
        self.ctx.call(
            move |services| services.journal.notes_for_commit(&hash, repository),
            move |result| {
                if this.detail_generation.get() != generation {
                    return;
                }
                // Missing notes must not hide the commit itself.
                match result {
                    Ok(notes) => this.details.show_notes(&notes),
                    Err(error) => tracing::warn!(%error, "could not look up notes"),
                }
            },
        );
    }

    /// Hands the journal a new note about the commit being shown.
    fn start_note(&self) {
        let Some(commit) = self.current_commit.borrow().clone() else {
            return;
        };
        let repository = self
            .repo
            .borrow()
            .as_ref()
            .and_then(|repo| repo.checkout.repository_id);
        let input = links::note_about_commit(repository, commit.as_str(), &self.selection.borrow());
        let new_note = self.new_note.borrow().clone();
        if let Some(new_note) = new_note {
            new_note(input);
        }
    }

    fn load_diff(self: &Rc<Self>, target: Option<FileTarget>) {
        let generation = self.diff_generation.get() + 1;
        self.diff_generation.set(generation);
        let Some(target) = target else { return };
        let Some(source) = target.source else {
            self.details.show_diff_message(target.note);
            return;
        };
        let Some(path) = self.repo.borrow().as_ref().map(|r| r.checkout.path.clone()) else {
            return;
        };
        self.details.show_diff_message("Loading diff…");

        let this = Rc::clone(self);
        let change = target.change;
        self.ctx.run(
            move |services| async move { services.history.file_diff(&path, &source, &change).await },
            move |result| {
                if this.diff_generation.get() != generation {
                    return;
                }
                match result {
                    Ok(diff) => this.details.show_diff(&diff),
                    Err(error) => this.details.show_diff_message(&user_message(&error)),
                }
            },
        );
    }
}

/// Labels shown beside commits: current branch first, then other local
/// branches, remote branches and tags.
fn decorations(refs: &[GitRef]) -> HashMap<CommitId, Vec<Decoration>> {
    let mut map: HashMap<CommitId, Vec<Decoration>> = HashMap::new();
    for reference in refs {
        map.entry(reference.target.clone())
            .or_default()
            .push(Decoration {
                text: reference.short_name().to_owned(),
                kind: reference.kind,
                is_head: reference.is_head,
            });
    }
    let rank = |d: &Decoration| match (d.is_head, d.kind) {
        (true, _) => 0,
        (_, RefKind::LocalBranch) => 1,
        (_, RefKind::RemoteBranch) => 2,
        (_, RefKind::Tag) => 3,
    };
    for labels in map.values_mut() {
        labels.sort_by_key(rank);
    }
    map
}
