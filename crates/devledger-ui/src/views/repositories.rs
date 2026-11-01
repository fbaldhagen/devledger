use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use devledger_application::ApplicationResult;
use devledger_application::status::{CheckoutObservation, CheckoutStatus};
use devledger_domain::repositories::{LocalCheckout, LocalCheckoutId, Repository, RepositoryId};
use gtk4 as gtk;
use gtk4::gio;
use gtk4::prelude::*;

use super::{clear_list, heading, parent_window, provider_label, remote_summary};
use crate::components::{
    FieldSpec, FormSpec, MasterList, MasterListConfig, RowContent, present_form, status_page,
};
use crate::context::UiContext;
use crate::errors::user_message;
use crate::format;
use crate::scan::{ScanController, ScanOutcome, ScanState, summary_line};
use crate::status_text::{problem_message, summarise};

const NO_SELECTION: &str = "none";
const DETAIL: &str = "detail";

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
    on_open: Rc<dyn Fn(LocalCheckoutId)>,
    anchor: gtk::Paned,
    list: Rc<MasterList<Repository>>,
    pane: DetailPane,
    scan_button: gtk::Button,
    was_scanning: Cell<bool>,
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
        on_open: Rc<dyn Fn(LocalCheckoutId)>,
    ) -> Self {
        let list = MasterList::new(MasterListConfig {
            row: repository_row,
            search_text: repository_search_text,
            search_placeholder: "Search repositories",
            empty_icon: "drive-harddisk-symbolic",
            empty_title: "No repositories yet",
            empty_description: "Use Add Folder to register a repository, or Scan to find the ones in your configured folders.",
        });
        let pane = DetailPane::new();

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
            scan: scan.clone(),
            on_open,
            anchor: paned.clone(),
            list,
            pane,
            scan_button: gtk::Button::with_label("Scan"),
            was_scanning: Cell::new(false),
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
}

fn repository_row(repository: &Repository) -> RowContent {
    RowContent {
        title: repository.name.to_string(),
        subtitle: remote_summary(repository),
        dimmed: false,
    }
}

fn repository_search_text(repository: &Repository) -> String {
    let owner = repository
        .remote
        .as_ref()
        .map_or("", |remote| remote.owner.as_str());
    format!("{} {} {owner}", repository.name, repository.description).to_lowercase()
}

impl Inner {
    fn wire(this: &Rc<Self>) {
        this.list.connect_retry({
            let this = Rc::clone(this);
            move || this.reload()
        });
        this.list.connect_selection_changed({
            let this = Rc::clone(this);
            move |repository| this.on_selection(repository.map(|r| r.id))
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

    // ---------- loading ----------

    fn reload(self: &Rc<Self>) {
        let generation = self.list_generation.get() + 1;
        self.list_generation.set(generation);
        self.list.show_loading_if_first_load();

        let this = Rc::clone(self);
        self.ctx.call(
            |services| services.repositories.list_repositories(),
            move |result| {
                if this.list_generation.get() != generation {
                    return;
                }
                match result {
                    Ok(repositories) => this.apply_repositories(repositories),
                    Err(error) => this.list.show_error(&user_message(&error)),
                }
            },
        );
    }

    fn apply_repositories(self: &Rc<Self>, repositories: Vec<Repository>) {
        let wanted = self.selected.get();
        let reselected = self.list.set_items(repositories, |r| Some(r.id) == wanted);
        match (reselected, wanted) {
            (true, Some(id)) => self.load_detail(id),
            _ => self.clear_selection(),
        }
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
        if repository.description.is_empty() {
            pane.description.set_text("No description.");
            pane.description.add_css_class("dim-label");
        } else {
            pane.description.set_text(&repository.description);
            pane.description.remove_css_class("dim-label");
        }
        pane.remote.set_text(&remote_details(repository));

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

/// Provider metadata as plain text; a note for local-only repositories.
fn remote_details(repository: &Repository) -> String {
    let Some(remote) = &repository.remote else {
        return "Local only. Not linked to a remote repository.".to_owned();
    };
    let mut lines = vec![
        format!("Provider: {}", provider_label(remote.provider)),
        format!("Owner: {}", remote.owner),
    ];
    if let Some(url) = &remote.url {
        lines.push(format!("URL: {url}"));
    }
    if let Some(visibility) = remote.visibility {
        lines.push(format!("Visibility: {}", visibility.as_str()));
    }
    if let Some(branch) = &remote.default_branch {
        lines.push(format!("Default branch: {branch}"));
    }
    lines.join("\n")
}

/// The live-status labels shown under one checkout.
struct StatusBlock {
    root: gtk::Box,
    headline: gtk::Label,
    upstream: gtk::Label,
    changes: gtk::Label,
    notes: gtk::Label,
    checked: gtk::Label,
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
        };
        for widget in [
            &block.headline,
            &block.upstream,
            &block.changes,
            &block.notes,
            &block.checked,
        ] {
            block.root.append(widget);
        }
        block.show_checking();
        block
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
struct DetailPane {
    root: gtk::Stack,
    title: gtk::Label,
    description: gtk::Label,
    remote: gtk::Label,
    add_checkout_button: gtk::Button,
    refresh_button: gtk::Button,
    checkouts: gtk::ListBox,
    checkouts_frame: gtk::Frame,
    no_checkouts: gtk::Label,
}

impl DetailPane {
    fn new() -> Self {
        let title = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .selectable(true)
            .css_classes(["title-2"])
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
            .css_classes(["dim-label"])
            .build();

        let add_checkout_button = gtk::Button::with_label("Add Checkout…");
        let refresh_button = gtk::Button::builder()
            .label("Refresh Status")
            .tooltip_text("Read the current state of each checkout from Git")
            .build();
        let heading_row = gtk::Box::builder().spacing(8).build();
        heading_row.append(&heading("Local checkouts"));
        heading_row.append(&refresh_button);
        heading_row.append(&add_checkout_button);

        let checkouts = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        let checkouts_frame = gtk::Frame::builder().child(&checkouts).build();
        let no_checkouts = gtk::Label::builder()
            .label("No local checkouts registered for this repository.")
            .xalign(0.0)
            .css_classes(["dim-label"])
            .build();

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(18)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .build();
        content.append(&title);
        content.append(&description);
        content.append(&remote);
        content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        content.append(&heading_row);
        content.append(&no_checkouts);
        content.append(&checkouts_frame);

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
            add_checkout_button,
            refresh_button,
            checkouts,
            checkouts_frame,
            no_checkouts,
        }
    }
}
