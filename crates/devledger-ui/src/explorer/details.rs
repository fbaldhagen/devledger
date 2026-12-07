//! The right-hand pane: commit (or local changes) details, file list, diff.

use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::rc::Rc;

use devledger_application::ports::EntrySummary;
use devledger_domain::git::{
    CommitDetails, CommitId, DiffSource, EntryKind, FileChange, FileDiff, WorkingTreeChanges,
    WorkingTreeEntry,
};
use devledger_domain::journal::JournalEntryId;
use gtk4 as gtk;
use gtk4::prelude::*;
use gtk4::{gdk, pango};

use super::text::{
    LineStyle, entry_change, entry_row, file_row, format_diff, working_tree_summary,
};
use crate::format;
use crate::links;

/// What the user picked in the file list.
#[derive(Debug, Clone)]
pub struct FileTarget {
    pub change: FileChange,
    /// `None` when Git cannot produce a diff (untracked or conflicted files).
    pub source: Option<DiffSource>,
    /// Why there is no diff, when `source` is `None`.
    pub note: &'static str,
}

type Handler<T> = RefCell<Option<Rc<dyn Fn(T)>>>;

const MAX_LINE_CHARS: usize = 2_000;

pub struct DetailsPane {
    root: gtk::Stack,
    title: gtk::Label,
    meta: gtk::Label,
    hash_row: gtk::Box,
    hash: gtk::Label,
    parents_row: gtk::Box,
    parents: gtk::Box,
    message: gtk::Label,
    /// Notes about the shown commit and the button that writes a new one;
    /// hidden for local changes.
    notes_box: gtk::Box,
    notes_heading: gtk::Label,
    notes_links: gtk::Box,
    new_note: gtk::Button,
    compare_row: gtk::Box,
    compare: gtk::DropDown,
    compare_model: gtk::StringList,
    summary: gtk::Label,
    files: gtk::ListBox,
    diff_view: gtk::TextView,
    targets: RefCell<Vec<FileTarget>>,
    /// Set while the compare drop-down is filled programmatically.
    updating: Cell<bool>,
    on_parent: Handler<CommitId>,
    on_compare: Handler<usize>,
    on_file: Handler<Option<FileTarget>>,
    on_new_note: Handler<()>,
    on_open_note: Handler<JournalEntryId>,
}

impl DetailsPane {
    #[must_use]
    #[allow(clippy::too_many_lines)] // constructing a widget tree is a flat list of builders
    pub fn new() -> Rc<Self> {
        let label = |css: &[&str]| {
            gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .selectable(true)
                .css_classes(css)
                .build()
        };
        let title = label(&["title-3"]);
        let meta = label(&["dim-label"]);
        let message = label(&[]);
        let summary = label(&["dim-label", "caption"]);

        let hash = gtk::Label::builder()
            .xalign(0.0)
            .selectable(true)
            .hexpand(true)
            // A 40-character hash must not set the pane's minimum width.
            .wrap(true)
            .wrap_mode(pango::WrapMode::Char)
            .css_classes(["monospace", "caption"])
            .build();
        let copy = gtk::Button::builder()
            .label("Copy")
            .css_classes(["flat"])
            .build();
        copy.update_property(&[gtk::accessible::Property::Label("Copy commit hash")]);
        let hash_row = gtk::Box::builder().spacing(6).build();
        hash_row.append(&hash);
        hash_row.append(&copy);

        let parents = gtk::Box::builder().spacing(4).build();
        let parents_row = gtk::Box::builder().spacing(6).build();
        parents_row.append(
            &gtk::Label::builder()
                .label("Parents")
                .css_classes(["dim-label"])
                .build(),
        );
        parents_row.append(&parents);

        let notes_heading = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["dim-label", "caption"])
            .visible(false)
            .build();
        let notes_links = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .build();
        let new_note = gtk::Button::builder()
            .label("Link a Note to This Commit…")
            .tooltip_text("Write a journal entry about this commit")
            .halign(gtk::Align::Start)
            .build();
        let notes_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .build();
        notes_box.append(&notes_heading);
        // A commit can have many notes; the list scrolls instead of pushing
        // the changed files out of sight.
        notes_box.append(
            &gtk::ScrolledWindow::builder()
                .child(&notes_links)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height(96)
                .build(),
        );
        notes_box.append(&new_note);

        let compare_model = gtk::StringList::new(&[]);
        let compare = gtk::DropDown::builder().model(&compare_model).build();
        let compare_row = gtk::Box::builder().spacing(6).visible(false).build();
        compare_row.append(
            &gtk::Label::builder()
                .label("Changes relative to")
                .css_classes(["dim-label"])
                .build(),
        );
        compare_row.append(&compare);

        let files = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .build();
        let files_frame = gtk::Frame::builder().child(&files).build();

        let info = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(14)
            .margin_end(14)
            .build();
        for widget in [
            title.upcast_ref::<gtk::Widget>(),
            meta.upcast_ref(),
            hash_row.upcast_ref(),
            parents_row.upcast_ref(),
            message.upcast_ref(),
            notes_box.upcast_ref(),
            compare_row.upcast_ref(),
            summary.upcast_ref(),
            files_frame.upcast_ref(),
        ] {
            info.append(widget);
        }
        let info_scroller = gtk::ScrolledWindow::builder()
            .child(&info)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .min_content_height(160)
            .build();

        let diff_view = gtk::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .monospace(true)
            .wrap_mode(gtk::WrapMode::None)
            .left_margin(8)
            .right_margin(8)
            .top_margin(6)
            .bottom_margin(6)
            .build();
        diff_view.update_property(&[gtk::accessible::Property::Label("File diff")]);
        create_tags(&diff_view.buffer());
        let diff_scroller = gtk::ScrolledWindow::builder()
            .child(&diff_view)
            .min_content_height(120)
            .build();

        let split = gtk::Paned::builder()
            .orientation(gtk::Orientation::Vertical)
            .start_child(&info_scroller)
            .end_child(&diff_scroller)
            .position(400)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .build();

        let root = gtk::Stack::builder().hexpand(true).vexpand(true).build();
        root.add_named(
            &crate::components::status_page(
                "view-list-symbolic",
                "No commit selected",
                "Select a commit to see its changes, or choose Local changes in the list on the left.",
                None,
            ),
            Some("empty"),
        );
        root.add_named(&split, Some("details"));
        root.set_visible_child_name("empty");

        let pane = Rc::new(Self {
            root,
            title,
            meta,
            hash_row,
            hash,
            parents_row,
            parents,
            message,
            notes_box,
            notes_heading,
            notes_links,
            new_note,
            compare_row,
            compare,
            compare_model,
            summary,
            files,
            diff_view,
            targets: RefCell::new(Vec::new()),
            updating: Cell::new(false),
            on_parent: RefCell::new(None),
            on_compare: RefCell::new(None),
            on_file: RefCell::new(None),
            on_new_note: RefCell::new(None),
            on_open_note: RefCell::new(None),
        });
        Self::wire(&pane, &copy);
        pane
    }

    #[must_use]
    pub fn widget(&self) -> &gtk::Stack {
        &self.root
    }

    pub fn connect_parent(&self, f: impl Fn(CommitId) + 'static) {
        *self.on_parent.borrow_mut() = Some(Rc::new(f));
    }

    pub fn connect_compare(&self, f: impl Fn(usize) + 'static) {
        *self.on_compare.borrow_mut() = Some(Rc::new(f));
    }

    pub fn connect_file(&self, f: impl Fn(Option<FileTarget>) + 'static) {
        *self.on_file.borrow_mut() = Some(Rc::new(f));
    }

    pub fn connect_new_note(&self, f: impl Fn(()) + 'static) {
        *self.on_new_note.borrow_mut() = Some(Rc::new(f));
    }

    pub fn connect_open_note(&self, f: impl Fn(JournalEntryId) + 'static) {
        *self.on_open_note.borrow_mut() = Some(Rc::new(f));
    }

    fn wire(this: &Rc<Self>, copy: &gtk::Button) {
        this.new_note.connect_clicked({
            let this = Rc::clone(this);
            move |_| {
                let callback = this.on_new_note.borrow().clone();
                if let Some(callback) = callback {
                    callback(());
                }
            }
        });
        copy.connect_clicked({
            let this = Rc::clone(this);
            move |button| button.clipboard().set_text(&this.hash.text())
        });
        this.compare.connect_selected_notify({
            let this = Rc::clone(this);
            move |drop_down| {
                if this.updating.get() {
                    return;
                }
                let callback = this.on_compare.borrow().clone();
                if let Some(callback) = callback {
                    callback(drop_down.selected() as usize);
                }
            }
        });
        this.files.connect_row_selected({
            let this = Rc::clone(this);
            move |_, row| {
                let target = row
                    .and_then(|row| usize::try_from(row.index()).ok())
                    .and_then(|index| this.targets.borrow().get(index).cloned());
                let callback = this.on_file.borrow().clone();
                if let Some(callback) = callback {
                    callback(target);
                }
            }
        });
    }

    pub fn show_empty(&self) {
        self.root.set_visible_child_name("empty");
    }

    // ----------------------------------------------------- commit

    /// Shows a commit. `parent_index` is which parent the file list is
    /// relative to (for the merge drop-down).
    pub fn show_commit(&self, details: &CommitDetails, parent_index: usize) {
        self.title
            .set_text(details.message.lines().next().unwrap_or_default());
        let when = format::timestamp(details.author.at);
        let mut meta = format!(
            "{} <{}> · {when}",
            details.author.name, details.author.email
        );
        if details.committer.name != details.author.name
            || details.committer.at != details.author.at
        {
            let _ = write!(
                meta,
                "\nCommitted by {} · {}",
                details.committer.name,
                format::timestamp(details.committer.at)
            );
        }
        self.meta.set_text(&meta);
        self.hash.set_text(details.id.as_str());
        self.hash_row.set_visible(true);

        self.fill_parents(&details.parents);
        let body = details
            .message
            .split_once('\n')
            .map_or("", |(_, rest)| rest.trim_start_matches('\n'));
        self.message.set_text(body);
        self.message.set_visible(!body.is_empty());

        self.fill_compare(&details.parents, parent_index);
        // The notes arrive separately (`show_notes`); until then show none.
        self.clear_notes();
        self.notes_box.set_visible(true);

        let (added, removed) = details.line_totals();
        let files = details.files.len();
        let mut summary = format!(
            "{} · +{added} -{removed}",
            crate::text::count(u32::try_from(files).unwrap_or(u32::MAX), "file")
        );
        if details.files_truncated {
            summary.push_str(" · list cut short");
        }
        if details.compared_to.is_none() {
            summary.push_str(" · initial commit");
        }
        self.summary.set_text(&summary);

        let source = DiffSource::Commit {
            id: details.id.clone(),
            parent: details.compared_to.clone(),
        };
        let targets: Vec<FileTarget> = details
            .files
            .iter()
            .map(|change| FileTarget {
                change: change.clone(),
                source: Some(source.clone()),
                note: "",
            })
            .collect();
        let rows: Vec<(String, String)> = details.files.iter().map(file_row).collect();
        self.fill_files(targets, &rows);
        self.root.set_visible_child_name("details");
    }

    fn clear_notes(&self) {
        while let Some(child) = self.notes_links.first_child() {
            self.notes_links.remove(&child);
        }
        self.notes_heading.set_visible(false);
    }

    /// Lists the notes about the shown commit, each a link to the journal.
    pub fn show_notes(self: &Rc<Self>, notes: &[EntrySummary]) {
        self.clear_notes();
        self.notes_heading
            .set_text(&links::notes_heading(notes.len()));
        self.notes_heading.set_visible(true);
        for note in notes {
            let (title, detail) = links::note_link(note, &format::timestamp);
            let button = gtk::Button::builder()
                .label(format!("{title}  ({detail})"))
                .css_classes(["flat"])
                .halign(gtk::Align::Start)
                .tooltip_text("Open this note in the Journal")
                .build();
            button.connect_clicked({
                let this = Rc::clone(self);
                let id = note.id;
                move |_| {
                    let callback = this.on_open_note.borrow().clone();
                    if let Some(callback) = callback {
                        callback(id);
                    }
                }
            });
            self.notes_links.append(&button);
        }
    }

    fn fill_parents(&self, parents: &[CommitId]) {
        while let Some(child) = self.parents.first_child() {
            self.parents.remove(&child);
        }
        for parent in parents {
            let button = gtk::Button::builder()
                .label(parent.short())
                .css_classes(["flat", "monospace"])
                .tooltip_text("Show this parent in the history")
                .build();
            let this_handler = self.on_parent.borrow().clone();
            let id = parent.clone();
            button.connect_clicked(move |_| {
                if let Some(callback) = &this_handler {
                    callback(id.clone());
                }
            });
            self.parents.append(&button);
        }
        if parents.is_empty() {
            self.parents.append(
                &gtk::Label::builder()
                    .label("none (initial commit)")
                    .css_classes(["dim-label"])
                    .build(),
            );
        }
        self.parents_row.set_visible(true);
    }

    fn fill_compare(&self, parents: &[CommitId], selected: usize) {
        self.updating.set(true);
        let count = self.compare_model.n_items();
        self.compare_model.splice(0, count, &[]);
        if parents.len() > 1 {
            for (index, parent) in parents.iter().enumerate() {
                self.compare_model
                    .append(&format!("Parent {} ({})", index + 1, parent.short()));
            }
            self.compare
                .set_selected(u32::try_from(selected).unwrap_or(0));
        }
        self.compare_row.set_visible(parents.len() > 1);
        self.updating.set(false);
    }

    // -------------------------------------------------- local changes

    pub fn show_local_changes(&self, changes: &WorkingTreeChanges) {
        self.title.set_text("Local changes");
        self.meta.set_text(
            "Files changed in your working tree and index. Nothing here is committed yet.",
        );
        self.hash_row.set_visible(false);
        self.parents_row.set_visible(false);
        self.message.set_visible(false);
        self.notes_box.set_visible(false);
        self.compare_row.set_visible(false);
        self.summary.set_text(&working_tree_summary(changes));

        let targets: Vec<FileTarget> = changes.entries.iter().map(local_target).collect();
        let rows: Vec<(String, String)> = changes.entries.iter().map(entry_row).collect();
        self.fill_files(targets, &rows);
        self.root.set_visible_child_name("details");
    }

    // ---------------------------------------------------------- files

    fn fill_files(&self, targets: Vec<FileTarget>, rows: &[(String, String)]) {
        // Rebuild without emitting a selection for every removed row.
        *self.targets.borrow_mut() = Vec::new();
        while let Some(child) = self.files.first_child() {
            self.files.remove(&child);
        }
        *self.targets.borrow_mut() = targets;
        for (title, subtitle) in rows {
            let row = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(1)
                .margin_top(5)
                .margin_bottom(5)
                .margin_start(8)
                .margin_end(8)
                .build();
            row.append(
                &gtk::Label::builder()
                    .label(title)
                    .xalign(0.0)
                    .ellipsize(gtk::pango::EllipsizeMode::Middle)
                    .tooltip_text(title)
                    .build(),
            );
            row.append(
                &gtk::Label::builder()
                    .label(subtitle)
                    .xalign(0.0)
                    .css_classes(["dim-label", "caption"])
                    .build(),
            );
            self.files.append(&row);
        }
        if let Some(first) = self.files.row_at_index(0) {
            self.files.select_row(Some(&first));
        } else {
            self.show_diff_message("This commit changes no files.");
            let callback = self.on_file.borrow().clone();
            if let Some(callback) = callback {
                callback(None);
            }
        }
    }

    // ----------------------------------------------------------- diff

    pub fn show_diff_message(&self, message: &str) {
        self.diff_view.buffer().set_text(message);
        let buffer = self.diff_view.buffer();
        if let Some(tag) = buffer.tag_table().lookup("note") {
            buffer.apply_tag(&tag, &buffer.start_iter(), &buffer.end_iter());
        }
    }

    pub fn show_diff(&self, diff: &FileDiff) {
        let lines = format_diff(diff);
        let text = lines
            .iter()
            .map(|line| clip(&line.text))
            .collect::<Vec<_>>()
            .join("\n");
        let buffer = self.diff_view.buffer();
        buffer.set_text(&text);

        let table = buffer.tag_table();
        for (number, line) in lines.iter().enumerate() {
            let name = match line.style {
                LineStyle::Added => "added",
                LineStyle::Removed => "removed",
                LineStyle::Hunk => "hunk",
                LineStyle::Note => "note",
                LineStyle::Context => continue,
            };
            let Some(tag) = table.lookup(name) else {
                continue;
            };
            let Some(start) = buffer.iter_at_line(i32::try_from(number).unwrap_or(i32::MAX)) else {
                continue;
            };
            let mut end = start;
            end.forward_to_line_end();
            buffer.apply_tag(&tag, &start, &end);
        }
        // Start at the top of the diff.
        self.diff_view
            .scroll_to_iter(&mut buffer.start_iter(), 0.0, false, 0.0, 0.0);
    }
}

fn clip(line: &str) -> String {
    if line.chars().count() > MAX_LINE_CHARS {
        let cut: String = line.chars().take(MAX_LINE_CHARS).collect();
        format!("{cut}… (line cut)")
    } else {
        line.to_owned()
    }
}

fn local_target(entry: &WorkingTreeEntry) -> FileTarget {
    let (source, note) = match entry.kind {
        EntryKind::Staged => (Some(DiffSource::Staged), ""),
        EntryKind::Unstaged => (Some(DiffSource::Unstaged), ""),
        EntryKind::Untracked => (
            None,
            "This file is not tracked by Git yet, so there is nothing to compare it with.",
        ),
        EntryKind::Conflicted => (
            None,
            "This file has merge conflicts. Open it in your editor to resolve them.",
        ),
    };
    FileTarget {
        change: entry_change(entry),
        source,
        note,
    }
}

fn create_tags(buffer: &gtk::TextBuffer) {
    let tint = |r: f32, g: f32, b: f32, a: f32| gdk::RGBA::new(r, g, b, a);
    // Translucent tints read correctly on both light and dark themes.
    let _ = buffer.create_tag(
        Some("added"),
        &[("paragraph-background-rgba", &tint(0.18, 0.76, 0.49, 0.22))],
    );
    let _ = buffer.create_tag(
        Some("removed"),
        &[("paragraph-background-rgba", &tint(0.88, 0.11, 0.14, 0.20))],
    );
    let _ = buffer.create_tag(
        Some("hunk"),
        &[("paragraph-background-rgba", &tint(0.21, 0.52, 0.89, 0.14))],
    );
    let _ = buffer.create_tag(
        Some("note"),
        &[
            ("style", &gtk::pango::Style::Italic),
            ("foreground-rgba", &tint(0.5, 0.5, 0.5, 1.0)),
        ],
    );
}
