//! The "Backup and export" part of Settings.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use devledger_application::ApplicationResult;
use gtk4 as gtk;
use gtk4::gio;
use gtk4::prelude::*;

use super::{heading, parent_window};
use crate::backup::{backup_summary, export_summary};
use crate::context::UiContext;
use crate::errors::user_message;

/// Two buttons, each of which asks for a folder and writes a new item in it.
/// Neither can replace anything: names that are taken get a number.
pub struct BackupSection {
    root: gtk::Box,
}

struct Inner {
    ctx: UiContext,
    root: gtk::Box,
    export_button: gtk::Button,
    backup_button: gtk::Button,
    spinner: gtk::Spinner,
    result: gtk::Label,
    /// True while a write is running; one at a time.
    busy: Cell<bool>,
}

fn dim(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label"])
        .build()
}

impl BackupSection {
    pub fn new(ctx: &UiContext) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .build();
        root.append(&heading("Backup and export"));
        root.append(&dim(
            "Export Notes saves your journal entries, decisions and next actions as Markdown \
             files you can read anywhere, plus a manifest. Back Up Database saves a complete, \
             checked copy of everything DevLedger stores. Both create a new item in the folder \
             you choose and never replace existing files.",
        ));

        let export_button = gtk::Button::with_label("Export Notes…");
        let backup_button = gtk::Button::with_label("Back Up Database…");
        let spinner = gtk::Spinner::builder().visible(false).build();
        let row = gtk::Box::builder().spacing(8).build();
        row.append(&export_button);
        row.append(&backup_button);
        row.append(&spinner);
        root.append(&row);

        let result = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .selectable(true)
            .visible(false)
            .build();
        root.append(&result);

        let inner = Rc::new(Inner {
            ctx: ctx.clone(),
            root: root.clone(),
            export_button: export_button.clone(),
            backup_button: backup_button.clone(),
            spinner,
            result,
            busy: Cell::new(false),
        });
        export_button.connect_clicked({
            let inner = Rc::clone(&inner);
            move |_| {
                inner.choose_folder("Choose where to save the export", |services, folder| {
                    services
                        .export
                        .export_notes(&folder)
                        .map(|report| export_summary(&report))
                });
            }
        });
        backup_button.connect_clicked({
            let inner = Rc::clone(&inner);
            move |_| {
                inner.choose_folder("Choose where to save the backup", |services, folder| {
                    services
                        .export
                        .back_up_database(&folder)
                        .map(|report| backup_summary(&report))
                });
            }
        });
        Self { root }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }
}

impl Inner {
    fn set_busy(&self, busy: bool) {
        self.busy.set(busy);
        self.export_button.set_sensitive(!busy);
        self.backup_button.set_sensitive(!busy);
        self.spinner.set_visible(busy);
        self.spinner.set_spinning(busy);
    }

    fn choose_folder(
        self: &Rc<Self>,
        title: &str,
        work: impl FnOnce(&devledger_application::AppServices, PathBuf) -> ApplicationResult<String>
        + Send
        + 'static,
    ) {
        if self.busy.get() {
            return;
        }
        let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
        let this = Rc::clone(self);
        dialog.select_folder(
            parent_window(&self.root).as_ref(),
            gio::Cancellable::NONE,
            move |chosen| match chosen {
                Ok(file) => match file.path() {
                    Some(folder) => this.run(folder, work),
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

    fn run(
        self: &Rc<Self>,
        folder: PathBuf,
        work: impl FnOnce(&devledger_application::AppServices, PathBuf) -> ApplicationResult<String>
        + Send
        + 'static,
    ) {
        self.set_busy(true);
        self.result.set_visible(false);
        let this = Rc::clone(self);
        self.ctx.call(
            move |services| work(services, folder),
            move |outcome| {
                this.set_busy(false);
                match outcome {
                    Ok(summary) => {
                        this.result.set_text(&summary);
                        this.result.set_visible(true);
                    }
                    Err(error) => this.ctx.banner().show_error(&user_message(&error)),
                }
            },
        );
    }
}
