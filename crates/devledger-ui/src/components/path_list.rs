use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk4 as gtk;
use gtk4::prelude::*;

/// A short list of folders, each with a Remove button, and an empty message.
#[derive(Debug, Clone)]
pub struct PathList {
    root: gtk::Box,
    frame: gtk::Frame,
    list: gtk::ListBox,
    empty: gtk::Label,
}

impl PathList {
    #[must_use]
    pub fn new(empty_text: &str) -> Self {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        let frame = gtk::Frame::builder().child(&list).build();
        let empty = gtk::Label::builder()
            .label(empty_text)
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dim-label"])
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        root.append(&empty);
        root.append(&frame);
        Self {
            root,
            frame,
            list,
            empty,
        }
    }

    #[must_use]
    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Replaces the rows. `on_remove` receives the path of the clicked row.
    pub fn set_paths(&self, paths: &[PathBuf], on_remove: &Rc<dyn Fn(PathBuf)>) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        for path in paths {
            self.list.append(&row(path, on_remove));
        }
        self.frame.set_visible(!paths.is_empty());
        self.empty.set_visible(paths.is_empty());
    }
}

fn row(path: &Path, on_remove: &Rc<dyn Fn(PathBuf)>) -> gtk::Box {
    let text = path.to_string_lossy().into_owned();
    let label = gtk::Label::builder()
        .label(&text)
        .tooltip_text(&text)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .css_classes(["monospace"])
        .build();
    let remove = gtk::Button::builder()
        .label("Remove")
        .valign(gtk::Align::Center)
        .build();
    remove.update_property(&[gtk::accessible::Property::Label(&format!("Remove {text}"))]);
    remove.connect_clicked({
        let (path, on_remove) = (path.to_owned(), Rc::clone(on_remove));
        move |_| on_remove(path.clone())
    });

    let row = gtk::Box::builder()
        .spacing(8)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(10)
        .margin_end(10)
        .build();
    row.append(&label);
    row.append(&remove);
    row
}
