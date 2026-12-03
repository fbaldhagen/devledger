//! The search palette: a small window with a search box and grouped results.
//!
//! Type, move with Up/Down, press Enter (or click) to go to a result;
//! Escape closes. Results come from the full-text index; this file only
//! draws them.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use devledger_application::ports::{ArchiveFilter, SearchHit, SearchTarget};
use devledger_domain::projects::ProjectId;
use gtk4 as gtk;
use gtk4::glib;
use gtk4::prelude::*;

use crate::context::UiContext;
use crate::errors::user_message;
use crate::search;

struct Palette {
    ctx: UiContext,
    window: gtk::Window,
    entry: gtk::SearchEntry,
    status: gtk::Label,
    list: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    hits: RefCell<Vec<SearchHit>>,
    project_names: RefCell<HashMap<ProjectId, String>>,
    generation: Cell<u64>,
    on_open: Rc<dyn Fn(SearchTarget)>,
}

/// Opens the palette over `parent`. `on_open` is called, after the palette
/// has closed, with the place the person chose.
pub fn open(parent: &gtk::Window, ctx: &UiContext, on_open: Rc<dyn Fn(SearchTarget)>) {
    let entry = gtk::SearchEntry::builder()
        .placeholder_text("Search projects, repositories, notes, decisions, actions")
        .hexpand(true)
        .build();
    entry.update_property(&[gtk::accessible::Property::Label("Search")]);
    let status = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label"])
        .margin_start(12)
        .margin_end(12)
        .build();
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .activate_on_single_click(true)
        .build();
    let scroller = gtk::ScrolledWindow::builder()
        .child(&list)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(&entry);
    content.append(&status);
    content.append(&scroller);

    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Search")
        .default_width(640)
        .default_height(520)
        .child(&content)
        .build();

    let palette = Rc::new(Palette {
        ctx: ctx.clone(),
        window: window.clone(),
        entry,
        status,
        list,
        scroller,
        hits: RefCell::new(Vec::new()),
        project_names: RefCell::new(HashMap::new()),
        generation: Cell::new(0),
        on_open,
    });
    Palette::wire(&palette);
    palette.show_intro();
    palette.load_project_names();
    window.present();
    palette.entry.grab_focus();
}

impl Palette {
    fn wire(this: &Rc<Self>) {
        // The entry already waits a moment after typing stops.
        this.entry.connect_search_changed({
            let this = Rc::clone(this);
            move |_| this.search()
        });
        this.entry.connect_activate({
            let this = Rc::clone(this);
            move |_| this.activate_current_or_first()
        });
        this.entry.connect_stop_search({
            let this = Rc::clone(this);
            move |_| this.window.close()
        });
        this.list.connect_row_activated({
            let this = Rc::clone(this);
            move |_, row| {
                if let Ok(index) = usize::try_from(row.index()) {
                    this.open_hit(index);
                }
            }
        });

        // Arrow keys move through the results while the cursor stays in the box.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let this = Rc::clone(this);
            move |_, key, _, _| match key {
                gtk::gdk::Key::Down => {
                    this.move_selection(1);
                    glib::Propagation::Stop
                }
                gtk::gdk::Key::Up => {
                    this.move_selection(-1);
                    glib::Propagation::Stop
                }
                gtk::gdk::Key::Escape => {
                    this.window.close();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        this.window.add_controller(keys);

        // A heading above the first result of each kind.
        this.list.set_header_func({
            let this = Rc::clone(this);
            move |row, before| {
                let hits = this.hits.borrow();
                let kind_of = |r: &gtk::ListBoxRow| {
                    usize::try_from(r.index())
                        .ok()
                        .and_then(|i| hits.get(i))
                        .map(|h| h.kind)
                };
                let kind = kind_of(row);
                if let Some(kind) = kind.filter(|k| Some(*k) != before.and_then(kind_of)) {
                    let heading = gtk::Label::builder()
                        .label(search::kind_title(kind))
                        .xalign(0.0)
                        .margin_top(8)
                        .margin_bottom(2)
                        .margin_start(12)
                        .css_classes(["heading", "dim-label"])
                        .build();
                    row.set_header(Some(&heading));
                } else {
                    row.set_header(None::<&gtk::Widget>);
                }
            }
        });
    }

    fn show_intro(&self) {
        self.status
            .set_text(&search::empty_text(&self.entry.text(), false));
    }

    fn load_project_names(self: &Rc<Self>) {
        let this = Rc::clone(self);
        self.ctx.call(
            |services| {
                services
                    .projects
                    .list_projects(ArchiveFilter::IncludeArchived)
            },
            move |result| {
                // Names are decoration: failing to load them loses nothing.
                if let Ok(projects) = result {
                    *this.project_names.borrow_mut() = projects
                        .into_iter()
                        .map(|p| (p.id, p.name.to_string()))
                        .collect();
                    this.render();
                }
            },
        );
    }

    fn search(self: &Rc<Self>) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        let typed = self.entry.text().to_string();
        if typed.trim().is_empty() {
            self.hits.borrow_mut().clear();
            self.render();
            self.show_intro();
            return;
        }
        let this = Rc::clone(self);
        let query = typed.clone();
        self.ctx.call(
            move |services| services.search.search(&query),
            move |result| {
                if this.generation.get() != generation {
                    return; // the text has changed since
                }
                match result {
                    Ok(hits) => {
                        *this.hits.borrow_mut() = hits;
                        this.render();
                        this.status
                            .set_text(&search::empty_text(&typed, this.hits.borrow().is_empty()));
                        this.move_selection_to_first();
                    }
                    Err(error) => {
                        this.hits.borrow_mut().clear();
                        this.render();
                        this.status.set_text(&user_message(&error));
                    }
                }
            },
        );
    }

    fn render(&self) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let hits = self.hits.borrow();
        let names = self.project_names.borrow();
        for hit in hits.iter() {
            self.list.append(&result_row(hit, &names));
        }
        drop(hits);
        self.list.invalidate_headers();
    }

    fn move_selection_to_first(&self) {
        let first = search::next_openable(&self.hits.borrow(), None, 1);
        self.select(first);
    }

    fn move_selection(&self, step: isize) {
        let current = self
            .list
            .selected_row()
            .and_then(|row| usize::try_from(row.index()).ok());
        let next = search::next_openable(&self.hits.borrow(), current, step);
        if next.is_some() {
            self.select(next);
        }
    }

    fn select(&self, index: Option<usize>) {
        let row = index
            .and_then(|i| i32::try_from(i).ok())
            .and_then(|i| self.list.row_at_index(i));
        self.list.select_row(row.as_ref());
        if let Some(row) = row {
            self.scroll_to(&row);
        }
    }

    /// Keeps the selected row in view (the box keeps the keyboard focus, so
    /// the list does not scroll by itself).
    fn scroll_to(&self, row: &gtk::ListBoxRow) {
        let Some(bounds) = row.compute_bounds(&self.list) else {
            return;
        };
        let adjustment = self.scroller.vadjustment();
        let (top, bottom) = (
            f64::from(bounds.y()),
            f64::from(bounds.y() + bounds.height()),
        );
        if top < adjustment.value() {
            adjustment.set_value(top);
        } else if bottom > adjustment.value() + adjustment.page_size() {
            adjustment.set_value(bottom - adjustment.page_size());
        }
    }

    fn activate_current_or_first(&self) {
        let chosen = self
            .list
            .selected_row()
            .and_then(|row| usize::try_from(row.index()).ok())
            .or_else(|| search::next_openable(&self.hits.borrow(), None, 1));
        if let Some(index) = chosen {
            self.open_hit(index);
        }
    }

    fn open_hit(&self, index: usize) {
        let target = self.hits.borrow().get(index).and_then(|hit| hit.open);
        if let Some(target) = target {
            self.window.close();
            (self.on_open)(target);
        }
    }
}

fn result_row(hit: &SearchHit, names: &HashMap<ProjectId, String>) -> gtk::ListBoxRow {
    let title = gtk::Label::builder()
        .label(&hit.title)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    let subtitle_text = search::subtitle(hit, names);
    let subtitle = gtk::Label::builder()
        .label(&subtitle_text)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["dim-label", "caption"])
        .visible(!subtitle_text.is_empty())
        .build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(&title);
    content.append(&subtitle);
    let row = gtk::ListBoxRow::builder()
        .child(&content)
        .activatable(hit.open.is_some())
        .selectable(hit.open.is_some())
        .build();
    row.update_property(&[gtk::accessible::Property::Label(&format!(
        "{}: {}",
        search::kind_title(hit.kind),
        hit.title
    ))]);
    row
}
