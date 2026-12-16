use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use devledger_application::ApplicationResult;
use devledger_application::github::AccountState;
use devledger_application::ports::{ActionScope, RemoteSyncState};
use devledger_application::status::{CheckoutObservation, CheckoutStatus};
use devledger_domain::common::Timestamp;
use devledger_domain::next_actions::NextActionInput;
use devledger_domain::repositories::{
    LocalCheckout, LocalCheckoutId, Provider, RemoteRelationship, Repository, RepositoryId,
    Visibility,
};
use gtk4 as gtk;
use gtk4::gio;
use gtk4::prelude::*;

use super::{NextActionsPanel, PanelContext, clear_list, parent_window};
use crate::components::{
    Card, FieldSpec, FormSpec, MasterList, MasterListConfig, RowContent, present_form, status_page,
};
use crate::context::UiContext;
use crate::errors::user_message;
use crate::format;
use crate::inventory::{self, Filter, InventoryEntry, REMOTE_ONLY_NOTE, Scope, Seen, Sort};
use crate::remote::{RefreshOutcome, RefreshState, RemoteRefreshController};
use crate::scan::{ScanController, ScanOutcome, ScanState, summary_line};
use crate::status_text::{problem_message, summarise};

const NO_SELECTION: &str = "none";
const DETAIL: &str = "detail";

/// A list row: an inventory entry with its text worked out for the current
/// filter and synchronisation state (list rows are built by plain functions).
struct RepoRow {
    entry: InventoryEntry,
    subtitle: String,
    dimmed: bool,
}

/// Everything one load of the list reads.
struct Loaded {
    entries: Vec<InventoryEntry>,
    state: RemoteSyncState,
    signed_in: bool,
}

/// The drop-downs above the list.
struct FilterControls {
    root: gtk::FlowBox,
    scope: gtk::DropDown,
    owner: gtk::DropDown,
    visibility: gtk::DropDown,
    language: gtk::DropDown,
    sort: gtk::DropDown,
}

/// A repository and its local checkouts.
struct RepositoryDetail {
    repository: Repository,
    checkouts: Vec<LocalCheckout>,
}

/// The "Repositories" section: inventory on the left, details on the right.
pub struct RepositoriesView {
    paned: gtk::Paned,
    inner: Rc<Inner>,
}

struct Inner {
    ctx: UiContext,
    scan: ScanController,
    refresh: RemoteRefreshController,
    on_open: Rc<dyn Fn(LocalCheckoutId)>,
    anchor: gtk::Paned,
    list: Rc<MasterList<RepoRow>>,
    pane: DetailPane,
    scan_button: gtk::Button,
    was_scanning: Cell<bool>,
    was_refreshing: Cell<bool>,
    sync_label: gtk::Label,
    github_button: gtk::Button,
    github_spinner: gtk::Spinner,
    filters: FilterControls,
    /// Set while the controls are changed by code, so it is not mistaken for
    /// the person changing them.
    updating_filters: Cell<bool>,
    all: RefCell<Vec<InventoryEntry>>,
    filter: RefCell<Filter>,
    sort: Cell<Sort>,
    sync_state: RefCell<RemoteSyncState>,
    signed_in: Cell<bool>,
    selected: Cell<Option<RepositoryId>>,
    current: RefCell<Option<RepositoryDetail>>,
    status_blocks: RefCell<Vec<(LocalCheckoutId, StatusBlock)>>,
    list_generation: Cell<u64>,
    detail_generation: Cell<u64>,
    status_generation: Cell<u64>,
}

impl RepositoriesView {
    pub fn new(
        ctx: &UiContext,
        scan: &ScanController,
        refresh: &RemoteRefreshController,
        on_open: Rc<dyn Fn(LocalCheckoutId)>,
    ) -> Self {
        let list = MasterList::new(MasterListConfig {
            row: repository_row,
            search_text: repository_search_text,
            search_placeholder: "Search repositories",
            empty_icon: "drive-harddisk-symbolic",
            empty_title: "No repositories to show",
            empty_description: "Add a folder, scan your folders, or refresh from GitHub. If filters are set, loosen them.",
        });
        let pane = DetailPane::new(ctx);

        let sync_label = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dim-label", "caption"])
            .build();
        let github_button = gtk::Button::builder()
            .label("Refresh from GitHub")
            .tooltip_text(
                "Read your repository list from GitHub. Nothing changes on GitHub or in your local repositories.",
            )
            .build();
        let github_spinner = gtk::Spinner::new();
        let filters = FilterControls::new();

        let github_row = gtk::Box::builder().spacing(8).build();
        github_row.append(&github_button);
        github_row.append(&github_spinner);
        let left = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["dl-list-column"])
            .build();
        let header = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .css_classes(["dl-list-toolbar"])
            .build();
        header.append(&sync_label);
        header.append(&github_row);
        header.append(&filters.root);
        left.append(&header);
        left.append(list.widget());

        let paned = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .start_child(&left)
            .end_child(&pane.root)
            .position(400)
            .resize_start_child(false)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .build();

        let inner = Rc::new(Inner {
            ctx: ctx.clone(),
            scan: scan.clone(),
            refresh: refresh.clone(),
            on_open,
            anchor: paned.clone(),
            list,
            pane,
            scan_button: gtk::Button::with_label("Scan"),
            was_scanning: Cell::new(false),
            was_refreshing: Cell::new(false),
            sync_label,
            github_button,
            github_spinner,
            filters,
            updating_filters: Cell::new(false),
            all: RefCell::new(Vec::new()),
            filter: RefCell::new(Filter::default()),
            sort: Cell::new(Sort::Name),
            sync_state: RefCell::new(RemoteSyncState::never(Provider::GitHub)),
            signed_in: Cell::new(false),
            selected: Cell::new(None),
            current: RefCell::new(None),
            status_blocks: RefCell::new(Vec::new()),
            list_generation: Cell::new(0),
            detail_generation: Cell::new(0),
            status_generation: Cell::new(0),
        });
        Inner::wire(&inner);
        Self { paned, inner }
    }

    pub fn widget(&self) -> &gtk::Paned {
        &self.paned
    }

    /// Loads fresh data from the database.
    pub fn reload(&self) {
        self.inner.reload();
    }

    /// Selects a repository for a search result, clearing the search and
    /// the filters so nothing hides it.
    pub fn focus(&self, id: RepositoryId) {
        self.inner.focus(id);
    }
}

fn repository_row(row: &RepoRow) -> RowContent {
    RowContent {
        title: inventory::row_title(&row.entry.repository),
        subtitle: row.subtitle.clone(),
        dimmed: row.dimmed,
    }
}

fn repository_search_text(row: &RepoRow) -> String {
    let repository = &row.entry.repository;
    let remote = repository.remote.as_ref();
    let owner = remote.map_or("", |remote| remote.owner.as_str());
    let language = remote
        .and_then(|remote| remote.details.as_ref())
        .and_then(|details| details.language.as_deref())
        .unwrap_or("");
    let provider_text = remote
        .and_then(|remote| remote.details.as_ref())
        .and_then(|details| details.description.as_deref())
        .unwrap_or("");
    format!(
        "{} {} {owner} {language} {provider_text}",
        repository.name, repository.description
    )
    .to_lowercase()
}

impl Inner {
    fn wire(this: &Rc<Self>) {
        this.list.connect_retry({
            let this = Rc::clone(this);
            move || this.reload()
        });
        this.list.connect_selection_changed({
            let this = Rc::clone(this);
            move |row| this.on_selection(row.map(|row| row.entry.repository.id))
        });

        let new_button = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text("New empty repository record")
            .build();
        new_button.update_property(&[gtk::accessible::Property::Label("New repository record")]);
        new_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.new_repository()
        });
        this.list.toolbar().append(&new_button);

        let add_folder = gtk::Button::builder()
            .label("Add Folder…")
            .tooltip_text("Register an existing Git repository")
            .build();
        add_folder.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.choose_repository_folder()
        });
        this.scan_button
            .set_tooltip_text(Some("Search your configured folders for repositories"));
        this.scan_button.connect_clicked({
            let scan = this.scan.clone();
            move |_| {
                if scan.is_running() {
                    scan.cancel();
                } else {
                    scan.start();
                }
            }
        });
        this.list.add_secondary(&add_folder);
        this.list.add_secondary(&this.scan_button);
        this.scan.subscribe({
            let this = Rc::clone(this);
            move |state| this.on_scan_state(state)
        });

        this.pane.add_checkout_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.choose_checkout_folder()
        });
        this.pane.refresh_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.refresh_status()
        });
        this.pane.github_link.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.open_on_github()
        });
        this.pane.pin_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.toggle_pin()
        });

        this.github_button.connect_clicked({
            let refresh = this.refresh.clone();
            move |_| refresh.start(false)
        });
        this.refresh.subscribe({
            let this = Rc::clone(this);
            move |state| this.on_refresh_state(state)
        });
        this.filters.connect_changed({
            let this = Rc::clone(this);
            move || this.on_filters_changed()
        });
    }

    // ---------- refreshing from GitHub ----------

    fn on_refresh_state(self: &Rc<Self>, state: &RefreshState) {
        let running = matches!(state, RefreshState::Running);
        self.github_spinner.set_spinning(running);
        self.github_spinner.set_visible(running);
        self.github_button.set_label(if running {
            "Refreshing…"
        } else {
            "Refresh from GitHub"
        });
        self.update_header();

        if let RefreshState::Finished { outcome, automatic } = state {
            if self.was_refreshing.get() {
                // Only announce results the person asked for, where they look.
                if !automatic && self.anchor.is_mapped() {
                    match outcome {
                        RefreshOutcome::Done(report) => {
                            self.ctx
                                .banner()
                                .show_info(&inventory::refresh_summary(report));
                        }
                        RefreshOutcome::Failed(message) => self.ctx.banner().show_error(message),
                    }
                }
                self.reload();
            }
        }
        self.was_refreshing.set(running);
    }

    /// How current the GitHub data is, and whether it can be refreshed now.
    fn update_header(&self) {
        let now = Timestamp::from_unix_millis(gtk::glib::real_time() / 1000);
        let line = inventory::sync_line(
            &self.sync_state.borrow(),
            self.signed_in.get(),
            &format::timestamp,
            now,
        );
        self.sync_label.set_text(&line.text);
        if line.warn {
            self.sync_label.add_css_class("warning");
        } else {
            self.sync_label.remove_css_class("warning");
        }
        let signed_in = self.signed_in.get();
        self.github_button
            .set_sensitive(signed_in && !self.refresh.is_running());
        self.github_button.set_tooltip_text(Some(if signed_in {
            "Read your repository list from GitHub. Nothing changes on GitHub or in your local repositories."
        } else {
            "Sign in to GitHub in Settings first."
        }));
    }

    // ---------- filtering ----------

    fn on_filters_changed(self: &Rc<Self>) {
        if self.updating_filters.get() {
            return;
        }
        let (filter, sort) = self.filters.read();
        *self.filter.borrow_mut() = filter;
        self.sort.set(sort);
        // The data is unchanged, so the open detail stays as it is.
        self.render(false);
    }

    /// Shows the entries that pass the current filter.
    fn render(self: &Rc<Self>, reload_detail: bool) {
        let state = self.sync_state.borrow();
        let account = state.account_id;
        let shown = inventory::apply(
            &self.all.borrow(),
            &self.filter.borrow(),
            self.sort.get(),
            account,
        );
        let rows: Vec<RepoRow> = shown
            .into_iter()
            .map(|entry| RepoRow {
                subtitle: inventory::row_subtitle(&entry, account, &state),
                dimmed: inventory::seen(&entry.repository, &state) == Seen::NotListed,
                entry,
            })
            .collect();
        drop(state);

        let wanted = self.selected.get();
        let reselected = self
            .list
            .set_items(rows, |row| Some(row.entry.repository.id) == wanted);
        match (reselected, wanted) {
            (true, Some(id)) if reload_detail => self.load_detail(id),
            (true, Some(_)) => {}
            _ => self.clear_selection(),
        }
    }

    /// Rebuilds the language menu from the data, keeping the chosen language
    /// when it still exists.
    fn refresh_language_menu(&self) {
        let languages = inventory::languages(&self.all.borrow());
        let mut filter = self.filter.borrow_mut();
        if filter
            .language
            .as_ref()
            .is_some_and(|chosen| !languages.contains(chosen))
        {
            filter.language = None;
        }
        self.updating_filters.set(true);
        self.filters
            .set_languages(&languages, filter.language.as_deref());
        self.updating_filters.set(false);
    }

    // ---------- opening GitHub ----------

    fn open_on_github(self: &Rc<Self>) {
        let Some(url) = self
            .current
            .borrow()
            .as_ref()
            .and_then(|detail| detail.repository.remote.as_ref()?.url.clone())
        else {
            return;
        };
        let banner = self.ctx.banner().clone();
        let window = parent_window(&self.anchor);
        gtk::UriLauncher::new(&url).launch(
            window.as_ref(),
            gio::Cancellable::NONE,
            move |result| {
                if result.is_err() {
                    banner.show_error(&format!(
                        "Couldn’t open a web browser. The address is {url}."
                    ));
                }
            },
        );
    }

    /// Pins the selected repository, or unpins it if it is pinned. The list
    /// is read again afterwards, so the order and the star follow.
    fn toggle_pin(self: &Rc<Self>) {
        let Some((id, pinned)) = self
            .current
            .borrow()
            .as_ref()
            .map(|detail| (detail.repository.id, detail.repository.is_pinned()))
        else {
            return;
        };
        let this = Rc::clone(self);
        self.ctx.call(
            move |services| services.repositories.set_pinned(id, !pinned),
            move |result| match result {
                Ok(_) => this.reload(),
                Err(error) => this.ctx.banner().show_error(&format!(
                    "Couldn’t change the pin. {}",
                    user_message(&error)
                )),
            },
        );
    }

    // ---------- fetching ----------

    /// Downloads new commits for one checkout. Only adds to the repository
    /// (remote-tracking branches); the working tree and local branches are
    /// not touched.
    fn fetch_checkout(self: &Rc<Self>, id: LocalCheckoutId, path: PathBuf, button: &gtk::Button) {
        button.set_sensitive(false);
        button.set_label("Fetching…");
        self.set_fetch_note(id, "Fetching…", false);

        let (this, button) = (Rc::clone(self), button.clone());
        self.ctx.run(
            move |services| async move { services.fetch.fetch(&path).await },
            move |result| {
                button.set_sensitive(true);
                button.set_label("Fetch");
                match result {
                    Ok(report) => {
                        this.set_fetch_note(
                            id,
                            &format!(
                                "Fetched {} at {}.",
                                report.remote,
                                format::time_of_day(report.fetched_at)
                            ),
                            false,
                        );
                        // Ahead/behind counts may have changed.
                        this.refresh_status();
                    }
                    Err(error) => {
                        this.set_fetch_note(
                            id,
                            &format!("Fetch failed. {}", user_message(&error)),
                            true,
                        );
                    }
                }
            },
        );
    }

    fn set_fetch_note(&self, id: LocalCheckoutId, text: &str, is_error: bool) {
        if let Some((_, block)) = self.status_blocks.borrow().iter().find(|(c, _)| *c == id) {
            block.show_fetch_note(text, is_error);
        }
    }

    // ---------- scanning ----------

    fn on_scan_state(self: &Rc<Self>, state: &ScanState) {
        let running = matches!(state, ScanState::Running);
        self.scan_button
            .set_label(if running { "Cancel Scan" } else { "Scan" });

        if let ScanState::Finished(outcome) = state {
            if self.was_scanning.get() {
                // Only announce results where the user is looking.
                if self.anchor.is_mapped() {
                    match outcome {
                        ScanOutcome::Done(report) => {
                            self.ctx.banner().show_info(&summary_line(report));
                        }
                        ScanOutcome::Failed(message) => self.ctx.banner().show_error(message),
                    }
                }
                self.reload();
            }
        }
        self.was_scanning.set(running);
    }

    fn focus(self: &Rc<Self>, id: RepositoryId) {
        self.list.clear_search();
        self.list.reveal_selection_on_next_load();
        self.updating_filters.set(true);
        self.filters.reset();
        self.updating_filters.set(false);
        *self.filter.borrow_mut() = Filter::default();
        self.selected.set(Some(id));
        self.reload();
    }

    // ---------- loading ----------

    fn reload(self: &Rc<Self>) {
        let generation = self.list_generation.get() + 1;
        self.list_generation.set(generation);
        self.list.show_loading_if_first_load();

        let this = Rc::clone(self);
        self.ctx.call(
            |services| -> ApplicationResult<Loaded> {
                let repositories = services.repositories.list_repositories()?;
                let with_checkout: HashSet<RepositoryId> = services
                    .repositories
                    .list_checkouts()?
                    .into_iter()
                    .filter_map(|checkout| checkout.repository_id)
                    .collect();
                // A locked keyring must not hide the inventory.
                let signed_in = services
                    .github
                    .status()
                    .is_ok_and(|status| matches!(status.state, AccountState::SignedIn { .. }));
                Ok(Loaded {
                    entries: repositories
                        .into_iter()
                        .map(|repository| InventoryEntry {
                            has_checkout: with_checkout.contains(&repository.id),
                            repository,
                        })
                        .collect(),
                    state: services.remote.state()?,
                    signed_in,
                })
            },
            move |result| {
                if this.list_generation.get() != generation {
                    return;
                }
                match result {
                    Ok(loaded) => this.apply_loaded(loaded),
                    Err(error) => this.list.show_error(&user_message(&error)),
                }
            },
        );
    }

    fn apply_loaded(self: &Rc<Self>, loaded: Loaded) {
        *self.all.borrow_mut() = loaded.entries;
        *self.sync_state.borrow_mut() = loaded.state;
        self.signed_in.set(loaded.signed_in);
        self.refresh_language_menu();
        self.update_header();
        self.render(true);
    }

    fn on_selection(self: &Rc<Self>, id: Option<RepositoryId>) {
        self.selected.set(id);
        match id {
            Some(id) => self.load_detail(id),
            None => self.clear_selection(),
        }
    }

    fn clear_selection(&self) {
        self.selected.set(None);
        self.current.borrow_mut().take();
        self.status_blocks.borrow_mut().clear();
        self.detail_generation.set(self.detail_generation.get() + 1);
        self.status_generation.set(self.status_generation.get() + 1);
        self.pane.root.set_visible_child_name(NO_SELECTION);
    }

    fn load_detail(self: &Rc<Self>, id: RepositoryId) {
        let generation = self.detail_generation.get() + 1;
        self.detail_generation.set(generation);

        let this = Rc::clone(self);
        self.ctx.call(
            move |services| -> ApplicationResult<RepositoryDetail> {
                Ok(RepositoryDetail {
                    repository: services.repositories.get_repository(id)?,
                    checkouts: services.repositories.checkouts_for_repository(id)?,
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

    fn show_detail(self: &Rc<Self>, detail: RepositoryDetail) {
        let repository = &detail.repository;
        let pane = &self.pane;

        pane.title.set_text(repository.name.as_str());
        let from_github = repository
            .remote
            .as_ref()
            .and_then(|remote| remote.details.as_ref()?.description.clone());
        match (repository.description.is_empty(), from_github) {
            (false, _) => {
                pane.description.set_text(&repository.description);
                pane.description.remove_css_class("dim-label");
            }
            (true, Some(text)) => {
                pane.description
                    .set_text(&format!("{text}\n(Description from GitHub.)"));
                pane.description.remove_css_class("dim-label");
            }
            (true, None) => {
                pane.description.set_text("No description.");
                pane.description.add_css_class("dim-label");
            }
        }
        let state = self.sync_state.borrow();
        pane.remote.set_text(
            &inventory::detail_lines(repository, state.account_id, &state, &format::timestamp)
                .join("\n"),
        );
        drop(state);
        pane.github_link
            .set_visible(repository.remote.as_ref().is_some_and(|r| r.url.is_some()));
        pane.pin_button
            .set_label(inventory::pin_button_label(repository));
        pane.pin_button
            .set_tooltip_text(Some(if repository.is_pinned() {
                "Stop keeping this repository at the top of the list"
            } else {
                "Keep this repository at the top of the list"
            }));
        pane.no_checkouts.set_text(if repository.remote.is_some() {
            REMOTE_ONLY_NOTE
        } else {
            "No local checkouts registered for this repository."
        });

        clear_list(&pane.checkouts);
        let mut blocks = Vec::new();
        for checkout in &detail.checkouts {
            let block = StatusBlock::new();
            pane.checkouts
                .append(&self.checkout_row(repository.id, checkout, &block));
            blocks.push((checkout.id, block));
        }
        *self.status_blocks.borrow_mut() = blocks;

        let has_checkouts = !detail.checkouts.is_empty();
        pane.checkouts_frame.set_visible(has_checkouts);
        pane.no_checkouts.set_visible(!has_checkouts);
        pane.refresh_button.set_visible(has_checkouts);

        // A repository can belong to several projects, so a new action here
        // names the repository only; the person can still link it elsewhere.
        pane.actions.show(PanelContext {
            scope: ActionScope::Repository(repository.id),
            links: NextActionInput {
                repository: Some(repository.id),
                ..NextActionInput::default()
            },
        });

        *self.current.borrow_mut() = Some(detail);
        pane.root.set_visible_child_name(DETAIL);
        self.refresh_status();
    }

    /// Reads live Git state for every checkout of the selected repository.
    fn refresh_status(self: &Rc<Self>) {
        let Some(checkouts) = self
            .current
            .borrow()
            .as_ref()
            .map(|detail| detail.checkouts.clone())
        else {
            return;
        };
        if checkouts.is_empty() {
            return;
        }
        let generation = self.status_generation.get() + 1;
        self.status_generation.set(generation);
        for (_, block) in self.status_blocks.borrow().iter() {
            block.show_checking();
        }
        self.pane.refresh_button.set_sensitive(false);

        let this = Rc::clone(self);
        self.ctx.run(
            move |services| async move { services.status.observe(&checkouts).await },
            move |statuses| {
                if this.status_generation.get() != generation {
                    return; // the selection changed or a newer refresh started
                }
                this.pane.refresh_button.set_sensitive(true);
                this.apply_statuses(&statuses);
            },
        );
    }

    fn apply_statuses(&self, statuses: &[CheckoutStatus]) {
        let blocks = self.status_blocks.borrow();
        for status in statuses {
            if let Some((_, block)) = blocks.iter().find(|(id, _)| *id == status.checkout_id) {
                block.apply(status);
            }
        }
    }

    fn checkout_row(
        self: &Rc<Self>,
        repository: RepositoryId,
        checkout: &LocalCheckout,
        block: &StatusBlock,
    ) -> gtk::Box {
        let path_text = checkout.path.to_string_lossy().into_owned();
        let path = gtk::Label::builder()
            .label(&path_text)
            .tooltip_text(&path_text)
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .css_classes(["monospace"])
            .build();

        let remove = gtk::Button::builder()
            .label("Remove")
            .valign(gtk::Align::Center)
            .build();
        remove.update_property(&[gtk::accessible::Property::Label(&format!(
            "Remove checkout {path_text}"
        ))]);
        remove.connect_clicked({
            let this = Rc::clone(self);
            let id = checkout.id;
            move |_| this.confirm_remove(repository, id, &path_text)
        });

        let header = gtk::Box::builder().spacing(8).build();
        header.append(&path);
        let fetch = gtk::Button::builder()
            .label("Fetch")
            .valign(gtk::Align::Center)
            .tooltip_text(
                "Download new commits from the remote. Adds remote-tracking branches only; your files, branches and changes are not touched.",
            )
            .build();
        fetch.update_property(&[gtk::accessible::Property::Label(&format!(
            "Fetch from the remote of {}",
            checkout.path.display()
        ))]);
        fetch.connect_clicked({
            let (this, id, location) = (Rc::clone(self), checkout.id, checkout.path.clone());
            move |button| this.fetch_checkout(id, location.clone(), button)
        });
        header.append(&fetch);
        let open = gtk::Button::builder()
            .label("Open in Explorer")
            .valign(gtk::Align::Center)
            .tooltip_text("Browse this checkout's history in the Git Explorer")
            .build();
        open.connect_clicked({
            let (on_open, id) = (Rc::clone(&self.on_open), checkout.id);
            move |_| on_open(id)
        });
        header.append(&open);
        header.append(&remove);

        let row = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(10)
            .margin_end(10)
            .build();
        row.append(&header);
        if let Some(name) = &checkout.display_name {
            row.append(
                &gtk::Label::builder()
                    .label(name)
                    .xalign(0.0)
                    .css_classes(["dim-label", "caption"])
                    .build(),
            );
        }
        row.append(&block.root);
        row
    }

    // ---------- actions ----------

    fn new_repository(self: &Rc<Self>) {
        let spec = FormSpec {
            title: "New Repository Record",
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
                    move |services| {
                        services
                            .repositories
                            .create_local_repository(&values[0], &values[1])
                    },
                    move |result| match result {
                        Ok(repository) => {
                            completion.success();
                            this.selected.set(Some(repository.id));
                            this.reload();
                        }
                        Err(error) => completion.failure(&user_message(&error)),
                    },
                );
            },
        );
    }

    /// Registers an existing Git repository chosen by the user.
    fn choose_repository_folder(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder()
            .title("Choose a Git repository folder")
            .modal(true)
            .build();
        let this = Rc::clone(self);
        dialog.select_folder(
            parent_window(&self.anchor).as_ref(),
            gio::Cancellable::NONE,
            move |result| match result {
                Ok(file) => match file.path() {
                    Some(path) => this.register_folder(path),
                    None => this
                        .ctx
                        .banner()
                        .show_error("Choose a folder on this computer."),
                },
                Err(error) if error.matches(gtk::DialogError::Dismissed) => {}
                Err(error) => {
                    tracing::warn!(%error, "folder chooser failed");
                    this.ctx
                        .banner()
                        .show_error("The folder chooser could not be opened.");
                }
            },
        );
    }

    fn register_folder(self: &Rc<Self>, path: PathBuf) {
        let this = Rc::clone(self);
        self.ctx.run(
            move |services| async move { services.discovery.register_manually(&path).await },
            move |result| match result {
                Ok(added) => {
                    this.ctx
                        .banner()
                        .show_info(&format!("Added “{}”.", added.repository.name));
                    this.selected.set(Some(added.repository.id));
                    this.reload();
                }
                Err(error) => this.ctx.banner().show_error(&user_message(&error)),
            },
        );
    }

    /// Adds another checkout (for example a second clone) to the selected repository.
    fn choose_checkout_folder(self: &Rc<Self>) {
        let Some(repository) = self.selected.get() else {
            return;
        };
        let dialog = gtk::FileDialog::builder()
            .title("Choose the repository folder")
            .modal(true)
            .build();
        let this = Rc::clone(self);
        dialog.select_folder(
            parent_window(&self.anchor).as_ref(),
            gio::Cancellable::NONE,
            move |result| match result {
                Ok(file) => match file.path() {
                    Some(path) => this.add_checkout(repository, path),
                    None => this
                        .ctx
                        .banner()
                        .show_error("Choose a folder on this computer."),
                },
                Err(error) if error.matches(gtk::DialogError::Dismissed) => {}
                Err(error) => {
                    tracing::warn!(%error, "folder chooser failed");
                    this.ctx
                        .banner()
                        .show_error("The folder chooser could not be opened.");
                }
            },
        );
    }

    fn add_checkout(self: &Rc<Self>, repository: RepositoryId, path: PathBuf) {
        let this = Rc::clone(self);
        self.ctx.call(
            move |services| {
                services
                    .repositories
                    .add_checkout(&path, Some(repository), None)
            },
            move |result| match result {
                Ok(_) => this.load_detail(repository),
                Err(error) => this.ctx.banner().show_error(&user_message(&error)),
            },
        );
    }

    fn confirm_remove(
        self: &Rc<Self>,
        repository: RepositoryId,
        checkout: LocalCheckoutId,
        path: &str,
    ) {
        let dialog = gtk::AlertDialog::builder()
            .message("Remove this checkout from DevLedger?")
            .detail(format!(
                "{path}\n\nOnly DevLedger’s record is removed. The folder and its files are not touched."
            ))
            .buttons(["Cancel", "Remove"])
            .cancel_button(0)
            .default_button(0)
            .modal(true)
            .build();
        let this = Rc::clone(self);
        dialog.choose(
            parent_window(&self.anchor).as_ref(),
            gio::Cancellable::NONE,
            move |answer| {
                if answer.is_ok_and(|button| button == 1) {
                    this.remove_checkout(repository, checkout);
                }
            },
        );
    }

    fn remove_checkout(self: &Rc<Self>, repository: RepositoryId, checkout: LocalCheckoutId) {
        let this = Rc::clone(self);
        self.ctx.call(
            move |services| services.repositories.remove_checkout(checkout),
            move |result| match result {
                Ok(()) => this.load_detail(repository),
                Err(error) => this.ctx.banner().show_error(&user_message(&error)),
            },
        );
    }
}

/// The live-status labels shown under one checkout.
struct StatusBlock {
    root: gtk::Box,
    headline: gtk::Label,
    upstream: gtk::Label,
    changes: gtk::Label,
    notes: gtk::Label,
    checked: gtk::Label,
    fetched: gtk::Label,
}

impl StatusBlock {
    fn new() -> Self {
        let label = |css: &[&str]| {
            gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .selectable(true)
                .css_classes(css)
                .build()
        };
        let block = Self {
            root: gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(2)
                .build(),
            headline: label(&[]),
            upstream: label(&["dim-label"]),
            changes: label(&[]),
            notes: label(&["warning"]),
            checked: label(&["dim-label", "caption"]),
            fetched: label(&["caption"]),
        };
        for widget in [
            &block.headline,
            &block.upstream,
            &block.changes,
            &block.notes,
            &block.checked,
            &block.fetched,
        ] {
            block.root.append(widget);
        }
        block.fetched.set_visible(false);
        block.show_checking();
        block
    }

    /// The outcome of the latest fetch of this checkout. Kept apart from the
    /// status labels: re-reading status must not erase it.
    fn show_fetch_note(&self, text: &str, is_error: bool) {
        self.fetched.set_text(text);
        if is_error {
            self.fetched.add_css_class("error");
            self.fetched.remove_css_class("dim-label");
        } else {
            self.fetched.remove_css_class("error");
            self.fetched.add_css_class("dim-label");
        }
        self.fetched.set_visible(true);
    }

    fn show_checking(&self) {
        self.headline.remove_css_class("error");
        self.headline.set_text("Checking…");
        self.headline.add_css_class("dim-label");
        for label in [&self.upstream, &self.changes, &self.notes, &self.checked] {
            label.set_visible(false);
        }
    }

    fn apply(&self, status: &CheckoutStatus) {
        self.headline.remove_css_class("dim-label");
        self.headline.remove_css_class("error");
        self.changes.remove_css_class("error");

        match &status.observation {
            CheckoutObservation::Snapshot(snapshot) => {
                let summary = summarise(snapshot);
                self.headline.set_text(&summary.headline);
                self.upstream.set_text(&summary.upstream);
                self.changes.set_text(&summary.changes);
                if summary.needs_attention {
                    self.changes.add_css_class("error");
                }
                self.notes.set_text(&summary.notes.join("\n"));
                self.notes.set_visible(!summary.notes.is_empty());
                self.upstream.set_visible(true);
                self.changes.set_visible(true);
            }
            problem => {
                self.headline
                    .set_text(&problem_message(problem).unwrap_or_default());
                self.headline.add_css_class("error");
                for label in [&self.upstream, &self.changes, &self.notes] {
                    label.set_visible(false);
                }
            }
        }
        // An absolute time never goes stale the way "2 minutes ago" would.
        self.checked.set_text(&format!(
            "Checked at {}",
            format::time_of_day(status.observed_at)
        ));
        self.checked.set_visible(true);
    }
}

/// Widgets of the right-hand detail pane.
/// The two buttons under a repository's title: pin and open on GitHub (hidden
/// until a repository with a page is shown).
fn header_buttons() -> (gtk::Button, gtk::Button) {
    let pin = gtk::Button::builder()
        .label("Pin")
        .halign(gtk::Align::Start)
        .tooltip_text("Keep this repository at the top of the list")
        .build();
    let github = gtk::Button::builder()
        .label("Open on GitHub")
        .halign(gtk::Align::Start)
        .tooltip_text("Open this repository's page in your web browser")
        .visible(false)
        .build();
    (pin, github)
}

fn button_row(first: &gtk::Button, second: &gtk::Button) -> gtk::Box {
    let row = gtk::Box::builder().spacing(8).build();
    row.append(first);
    row.append(second);
    row
}

struct DetailPane {
    root: gtk::Stack,
    title: gtk::Label,
    description: gtk::Label,
    remote: gtk::Label,
    github_link: gtk::Button,
    /// Pins or unpins the repository (ADR 0034); its label says which.
    pin_button: gtk::Button,
    add_checkout_button: gtk::Button,
    refresh_button: gtk::Button,
    checkouts: gtk::ListBox,
    checkouts_frame: gtk::Frame,
    no_checkouts: gtk::Label,
    /// Next actions that name this repository.
    actions: NextActionsPanel,
}

impl DetailPane {
    fn new(ctx: &UiContext) -> Self {
        let title = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .selectable(true)
            .css_classes(["dl-detail-title"])
            .build();
        let description = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .selectable(true)
            .build();
        let remote = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .selectable(true)
            .css_classes(["dl-meta"])
            .build();

        let (pin_button, github_link) = header_buttons();
        let add_checkout_button = gtk::Button::with_label("Add Checkout…");
        let refresh_button = gtk::Button::builder()
            .label("Refresh Status")
            .tooltip_text("Read the current state of each checkout from Git")
            .build();
        let checkouts_card = Card::plain("Local checkouts", None);
        checkouts_card.add_action(&refresh_button);
        checkouts_card.add_action(&add_checkout_button);

        let checkouts = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        let checkouts_frame = gtk::Frame::builder()
            .child(&checkouts)
            .css_classes(["dl-bare"])
            .build();
        let no_checkouts = gtk::Label::builder()
            .label("No local checkouts registered for this repository.")
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dl-meta", "dl-card-note"])
            .build();
        checkouts_card.append(&no_checkouts);
        checkouts_card.append(&checkouts_frame);

        let header = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .css_classes(["dl-detail-header"])
            .build();
        header.append(&title);
        header.append(&description);
        header.append(&remote);
        header.append(&button_row(&pin_button, &github_link));
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(16)
            .margin_top(16)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .build();
        body.append(checkouts_card.widget());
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
                "drive-harddisk-symbolic",
                "No repository selected",
                "Select a repository to see its details and the live state of its local checkouts.",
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
            description,
            remote,
            github_link,
            pin_button,
            add_checkout_button,
            refresh_button,
            checkouts,
            checkouts_frame,
            no_checkouts,
            actions,
        }
    }
}

impl FilterControls {
    fn new() -> Self {
        let make = |label: &str, options: &[&str]| {
            let dropdown = gtk::DropDown::from_strings(options);
            dropdown.update_property(&[gtk::accessible::Property::Label(label)]);
            dropdown.set_tooltip_text(Some(label));
            dropdown
        };
        let controls = Self {
            root: gtk::FlowBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .min_children_per_line(1)
                .max_children_per_line(3)
                .homogeneous(false)
                .row_spacing(4)
                .column_spacing(6)
                .build(),
            scope: make(
                "Show repositories by where they live",
                &[
                    "All repositories",
                    "With a local checkout",
                    "Remote only",
                    "Pinned",
                ],
            ),
            owner: make(
                "Filter by owner",
                &["Any owner", "Yours", "Organization", "Shared with you"],
            ),
            visibility: make(
                "Filter by visibility",
                &["Any visibility", "Public", "Private", "Internal"],
            ),
            language: make("Filter by language", &["Any language"]),
            sort: make("Sort order", &["Sort by name", "Sort by last push"]),
        };
        for dropdown in [
            &controls.scope,
            &controls.owner,
            &controls.visibility,
            &controls.language,
            &controls.sort,
        ] {
            controls.root.append(dropdown);
        }
        controls
    }

    fn connect_changed(&self, handler: impl Fn() + 'static) {
        let handler = Rc::new(handler);
        for dropdown in [
            &self.scope,
            &self.owner,
            &self.visibility,
            &self.language,
            &self.sort,
        ] {
            let handler = Rc::clone(&handler);
            dropdown.connect_selected_notify(move |_| handler());
        }
    }

    /// Back to "everything" (the sort order is left as it is).
    fn reset(&self) {
        for dropdown in [&self.scope, &self.owner, &self.visibility, &self.language] {
            dropdown.set_selected(0);
        }
    }

    /// What the controls currently ask for.
    fn read(&self) -> (Filter, Sort) {
        let scope = match self.scope.selected() {
            1 => Scope::WithCheckout,
            2 => Scope::RemoteOnly,
            3 => Scope::Pinned,
            _ => Scope::All,
        };
        let relationship = match self.owner.selected() {
            1 => Some(RemoteRelationship::Owned),
            2 => Some(RemoteRelationship::Organization),
            3 => Some(RemoteRelationship::Other),
            _ => None,
        };
        let visibility = match self.visibility.selected() {
            1 => Some(Visibility::Public),
            2 => Some(Visibility::Private),
            3 => Some(Visibility::Internal),
            _ => None,
        };
        let language = if self.language.selected() == 0 {
            None
        } else {
            self.language
                .selected_item()
                .and_downcast::<gtk::StringObject>()
                .map(|item| item.string().to_string())
        };
        let sort = if self.sort.selected() == 1 {
            Sort::RecentPush
        } else {
            Sort::Name
        };
        (
            Filter {
                scope,
                relationship,
                visibility,
                language,
            },
            sort,
        )
    }

    /// Replaces the language choices, selecting `chosen` if it is among them.
    fn set_languages(&self, languages: &[String], chosen: Option<&str>) {
        let mut options = vec!["Any language"];
        options.extend(languages.iter().map(String::as_str));
        self.language
            .set_model(Some(&gtk::StringList::new(&options)));
        let position = chosen
            .and_then(|chosen| languages.iter().position(|language| language == chosen))
            .map_or(0, |index| index + 1);
        self.language
            .set_selected(u32::try_from(position).unwrap_or(0));
    }
}
