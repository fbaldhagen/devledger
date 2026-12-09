use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use devledger_application::ApplicationResult;
use gtk4 as gtk;
use gtk4::gio;
use gtk4::prelude::*;

use super::backup_section::BackupSection;
use super::github_section::GitHubSection;
use super::{clear_list, heading, parent_window};
use crate::components::PathList;
use crate::context::UiContext;
use crate::errors::user_message;
use crate::remote::RemoteRefreshController;
use crate::scan::{ScanController, ScanOutcome, ScanState, issue_message, summary_line};

/// Settings loaded together.
struct Loaded {
    roots: Vec<PathBuf>,
    exclusions: Vec<PathBuf>,
    scan_on_launch: bool,
}

/// The "Settings" section: where DevLedger looks for repositories.
pub struct SettingsView {
    page: gtk::ScrolledWindow,
    github: GitHubSection,
    inner: Rc<Inner>,
}

struct Inner {
    ctx: UiContext,
    scan: ScanController,
    page: gtk::ScrolledWindow,
    roots: PathList,
    exclusions: PathList,
    scan_on_launch: gtk::CheckButton,
    /// Set while the checkbox is updated programmatically.
    loading: Cell<bool>,
    has_roots: Cell<bool>,
    scan_button: gtk::Button,
    cancel_button: gtk::Button,
    spinner: gtk::Spinner,
    result: gtk::Label,
    issues: gtk::ListBox,
    issues_frame: gtk::Frame,
}

impl SettingsView {
    #[allow(clippy::too_many_lines)] // one place that builds the whole page
    pub fn new(ctx: &UiContext, scan: &ScanController, refresh: &RemoteRefreshController) -> Self {
        let roots = PathList::new("No folders yet. Add the folder where you keep your code.");
        let exclusions = PathList::new("Nothing is excluded.");
        let scan_on_launch =
            gtk::CheckButton::with_label("Scan for repositories when DevLedger starts");
        let scan_button = gtk::Button::builder()
            .label("Scan Now")
            .css_classes(["suggested-action"])
            .build();
        let cancel_button = gtk::Button::builder()
            .label("Cancel")
            .visible(false)
            .build();
        let spinner = gtk::Spinner::builder().visible(false).build();
        let result = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .selectable(true)
            .build();
        let issues = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        let issues_frame = gtk::Frame::builder().child(&issues).visible(false).build();

        let add_root = gtk::Button::with_label("Add Folder…");
        let add_exclusion = gtk::Button::with_label("Exclude Folder…");

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(24)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .build();
        content.append(
            &gtk::Label::builder()
                .label("Settings")
                .xalign(0.0)
                .css_classes(["dl-page-title"])
                .build(),
        );
        let github = GitHubSection::new(ctx, refresh);
        github.widget().add_css_class("dl-panel");
        content.append(github.widget());

        let discovery = panel();
        discovery.append(&heading("Repository discovery"));
        discovery.append(&dim(
            "DevLedger looks for Git repositories only inside these folders. \
             Nothing else on your computer is scanned.",
        ));
        discovery.append(roots.widget());
        discovery.append(&left(&add_root));
        discovery.append(&heading("Excluded folders"));
        discovery.append(&dim(
            "Folders skipped during a scan, even when they are inside a searched folder.",
        ));
        discovery.append(exclusions.widget());
        discovery.append(&left(&add_exclusion));
        content.append(&discovery);

        let scanning = panel();
        scanning.append(&heading("Scanning"));
        scanning.append(&scan_on_launch);
        scanning.append(&dim(
            "Off by default. A scan reads folder names only; it never changes your repositories.",
        ));
        let scan_row = gtk::Box::builder().spacing(8).build();
        scan_row.append(&scan_button);
        scan_row.append(&cancel_button);
        scan_row.append(&spinner);
        scanning.append(&scan_row);
        scanning.append(&result);
        scanning.append(&issues_frame);
        content.append(&scanning);

        let backup = BackupSection::new(ctx);
        backup.widget().add_css_class("dl-panel");
        content.append(backup.widget());

        let page = gtk::ScrolledWindow::builder()
            .child(&content)
            .hexpand(true)
            .vexpand(true)
            .build();

        let inner = Rc::new(Inner {
            ctx: ctx.clone(),
            scan: scan.clone(),
            page: page.clone(),
            roots,
            exclusions,
            scan_on_launch,
            loading: Cell::new(false),
            has_roots: Cell::new(false),
            scan_button,
            cancel_button,
            spinner,
            result,
            issues,
            issues_frame,
        });
        Inner::wire(&inner, &add_root, &add_exclusion);
        Self {
            page,
            github,
            inner,
        }
    }

    pub fn widget(&self) -> &gtk::ScrolledWindow {
        &self.page
    }

    pub fn reload(&self) {
        self.inner.reload();
        self.github.reload();
    }
}

/// A raised group of related settings.
fn panel() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .css_classes(["dl-panel"])
        .build()
}

fn dim(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dl-meta"])
        .build()
}

fn left(button: &gtk::Button) -> gtk::Box {
    let row = gtk::Box::builder().build();
    row.append(button);
    row
}

impl Inner {
    fn wire(this: &Rc<Self>, add_root: &gtk::Button, add_exclusion: &gtk::Button) {
        add_root.connect_clicked({
            let this = Rc::clone(this);
            move |_| {
                this.choose_folder(
                    "Choose a folder to search for repositories",
                    |services, path| services.discovery.add_root(&path).map(|_| ()),
                );
            }
        });
        add_exclusion.connect_clicked({
            let this = Rc::clone(this);
            move |_| {
                this.choose_folder("Choose a folder to exclude", |services, path| {
                    services.discovery.add_exclusion(&path).map(|_| ())
                });
            }
        });

        this.scan_on_launch.connect_toggled({
            let this = Rc::clone(this);
            move |button| {
                if this.loading.get() {
                    return;
                }
                let enabled = button.is_active();
                this.ctx.call(
                    move |services| services.preferences.set_scan_on_launch(enabled),
                    {
                        let this = Rc::clone(&this);
                        move |result| {
                            if let Err(error) = result {
                                this.ctx.banner().show_error(&user_message(&error));
                                this.reload();
                            }
                        }
                    },
                );
            }
        });

        this.scan_button.connect_clicked({
            let scan = this.scan.clone();
            move |_| scan.start()
        });
        this.cancel_button.connect_clicked({
            let scan = this.scan.clone();
            move |_| scan.cancel()
        });
        this.scan.subscribe({
            let this = Rc::clone(this);
            move |state| this.show_scan_state(state)
        });
    }

    fn reload(self: &Rc<Self>) {
        let this = Rc::clone(self);
        self.ctx.call(
            |services| -> ApplicationResult<Loaded> {
                Ok(Loaded {
                    roots: services
                        .discovery
                        .list_roots()?
                        .into_iter()
                        .map(|r| r.path)
                        .collect(),
                    exclusions: services
                        .discovery
                        .list_exclusions()?
                        .into_iter()
                        .map(|e| e.path)
                        .collect(),
                    scan_on_launch: services.preferences.load()?.scan_on_launch,
                })
            },
            move |result| match result {
                Ok(loaded) => this.show(&loaded),
                Err(error) => this.ctx.banner().show_error(&user_message(&error)),
            },
        );
    }

    fn show(self: &Rc<Self>, loaded: &Loaded) {
        let remove_root: Rc<dyn Fn(PathBuf)> = Rc::new({
            let this = Rc::clone(self);
            move |path| {
                this.change(move |services| services.discovery.remove_root(&path));
            }
        });
        let remove_exclusion: Rc<dyn Fn(PathBuf)> = Rc::new({
            let this = Rc::clone(self);
            move |path| {
                this.change(move |services| services.discovery.remove_exclusion(&path));
            }
        });
        self.roots.set_paths(&loaded.roots, &remove_root);
        self.exclusions
            .set_paths(&loaded.exclusions, &remove_exclusion);

        self.loading.set(true);
        self.scan_on_launch.set_active(loaded.scan_on_launch);
        self.loading.set(false);
        self.has_roots.set(!loaded.roots.is_empty());
        self.refresh_scan_availability();
    }

    /// Scanning with nothing to scan is pointless; say so instead.
    fn refresh_scan_availability(&self) {
        let can_scan = self.has_roots.get() && !self.scan.is_running();
        self.scan_button.set_sensitive(can_scan);
        self.scan_button
            .set_tooltip_text((!self.has_roots.get()).then_some("Add a folder first"));
    }

    /// Applies a settings change, then reloads; failures go to the banner.
    fn change(
        self: &Rc<Self>,
        work: impl FnOnce(&devledger_application::AppServices) -> ApplicationResult<()> + Send + 'static,
    ) {
        let this = Rc::clone(self);
        self.ctx.call(work, move |result| {
            if let Err(error) = result {
                this.ctx.banner().show_error(&user_message(&error));
            }
            this.reload();
        });
    }

    fn choose_folder(
        self: &Rc<Self>,
        title: &str,
        apply: impl Fn(&devledger_application::AppServices, PathBuf) -> ApplicationResult<()>
        + Send
        + Clone
        + 'static,
    ) {
        let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
        let this = Rc::clone(self);
        dialog.select_folder(
            parent_window(&self.page).as_ref(),
            gio::Cancellable::NONE,
            move |result| match result {
                Ok(file) => match file.path() {
                    Some(path) => {
                        let apply = apply.clone();
                        this.change(move |services| apply(services, path));
                    }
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

    fn show_scan_state(&self, state: &ScanState) {
        let running = matches!(state, ScanState::Running);
        self.spinner.set_visible(running);
        self.spinner.set_spinning(running);
        self.cancel_button.set_visible(running);
        if running {
            self.scan_button.set_sensitive(false);
            self.scan_button.set_label("Scanning…");
            self.result.set_text("Looking for repositories…");
            self.result.remove_css_class("error");
        } else {
            self.scan_button.set_label("Scan Now");
            self.refresh_scan_availability();
        }

        clear_list(&self.issues);
        self.issues_frame.set_visible(false);
        if let ScanState::Finished(outcome) = state {
            match outcome {
                ScanOutcome::Done(report) => {
                    self.result.remove_css_class("error");
                    self.result.set_text(&summary_line(report));
                    for issue in &report.issues {
                        self.issues.append(
                            &gtk::Label::builder()
                                .label(issue_message(issue))
                                .xalign(0.0)
                                .wrap(true)
                                .selectable(true)
                                .margin_top(4)
                                .margin_bottom(4)
                                .margin_start(10)
                                .margin_end(10)
                                .build(),
                        );
                    }
                    self.issues_frame.set_visible(!report.issues.is_empty());
                }
                ScanOutcome::Failed(message) => {
                    self.result.add_css_class("error");
                    self.result.set_text(message);
                }
            }
        }
    }
}
