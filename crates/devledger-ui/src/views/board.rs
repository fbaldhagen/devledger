//! The Kanban board: one board per project, columns left to right, cards top
//! to bottom. Every move is available from a menu, so the whole board works
//! from the keyboard.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::Entry as MapEntry;
use std::rc::Rc;

use devledger_application::kanban::Board;
use devledger_application::ports::{ArchiveFilter, SearchTarget};
use devledger_application::{AppServices, ApplicationResult};
use devledger_domain::decisions::Decision;
use devledger_domain::journal::JournalEntry;
use devledger_domain::kanban::{Column, ColumnId, Task, TaskId, TaskInput};
use devledger_domain::projects::{Project, ProjectId};
use devledger_domain::repositories::RepositoryId;
use gtk4 as gtk;
use gtk4::prelude::*;
use gtk4::{gdk, gio, graphene, pango};

use super::journal::set_options;
use super::{heading, parent_window};
use crate::board::{
    self, CardLink, LinkNames, TaskForm, card_links, card_moves, column_moves, decision_label,
};
use crate::components::{FieldSpec, FormSpec, StateStack, first_available, present_form};
use crate::context::UiContext;
use crate::errors::user_message;
use crate::format;
use crate::navigation::Section;

const COLUMN_WIDTH: i32 = 290;

type Navigate = Rc<dyn Fn(SearchTarget)>;

/// A board as read, with the names its cards' links need.
struct Loaded {
    board: Board,
    names: LinkNames,
}

/// What a task form offers, read off the GTK thread.
struct ChoiceData {
    repositories: Vec<(RepositoryId, String)>,
    entries: Vec<JournalEntry>,
    decisions: Vec<Decision>,
}

pub struct BoardView {
    root: gtk::Box,
    inner: Rc<Inner>,
}

struct Inner {
    ctx: UiContext,
    root: gtk::Box,
    picker: gtk::DropDown,
    summary: gtk::Label,
    add_column: gtk::Button,
    columns_row: gtk::Box,
    /// The sideways scroller around the columns (it follows a drag near its edges).
    columns_scroller: gtk::ScrolledWindow,
    state: StateStack,
    projects: RefCell<Vec<Project>>,
    selected: Cell<Option<ProjectId>>,
    loaded: RefCell<Option<Loaded>>,
    generation: Cell<u64>,
    /// True while the picker is being filled in by code, not by the person.
    filling_picker: Cell<bool>,
    navigate: RefCell<Option<Navigate>>,
    /// What is being dragged right now, if anything. Drops only accept what
    /// the board itself started dragging, so nothing foreign can be dropped in.
    dragging: Cell<Option<Dragged>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dragged {
    Task(TaskId),
    Column(ColumnId),
}

/// One entry of a card or column menu.
struct MenuItem {
    label: String,
    enabled: bool,
    action: Box<dyn Fn()>,
}

/// A line of a menu: an item, or a separator.
enum Entry {
    Item(MenuItem),
    Separator,
}

impl Entry {
    fn item(label: impl Into<String>, action: impl Fn() + 'static) -> Self {
        Self::only_if(label, true, action)
    }

    fn only_if(label: impl Into<String>, enabled: bool, action: impl Fn() + 'static) -> Self {
        Self::Item(MenuItem {
            label: label.into(),
            enabled,
            action: Box::new(action),
        })
    }
}

impl BoardView {
    pub fn new(ctx: &UiContext) -> Self {
        let picker = gtk::DropDown::from_strings(&[]);
        picker.set_tooltip_text(Some("Project"));
        picker.update_property(&[gtk::accessible::Property::Label("Project")]);
        let summary = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["dim-label"])
            .build();
        let add_column = gtk::Button::with_label("New Column…");

        let header = gtk::Box::builder()
            .spacing(8)
            .margin_top(10)
            .margin_bottom(6)
            .margin_start(12)
            .margin_end(12)
            .build();
        header.append(&heading_label("Board"));
        header.append(&picker);
        header.append(&summary);
        header.append(&add_column);

        let columns_row = gtk::Box::builder()
            .spacing(10)
            .margin_start(12)
            .margin_end(12)
            .margin_bottom(12)
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .child(&columns_row)
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .hexpand(true)
            .vexpand(true)
            .build();

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .vexpand(true)
            .build();
        root.append(&header);

        let inner = Rc::new_cyclic(|weak: &std::rc::Weak<Inner>| {
            let retry = weak.clone();
            let state = StateStack::new(&scroller, move || {
                if let Some(this) = retry.upgrade() {
                    this.reload();
                }
            });
            Inner {
                ctx: ctx.clone(),
                root: root.clone(),
                picker,
                summary,
                add_column,
                columns_row,
                columns_scroller: scroller.clone(),
                state,
                projects: RefCell::new(Vec::new()),
                selected: Cell::new(None),
                loaded: RefCell::new(None),
                generation: Cell::new(0),
                filling_picker: Cell::new(false),
                navigate: RefCell::new(None),
                dragging: Cell::new(None),
            }
        });
        root.append(inner.state.widget());
        Inner::wire(&inner);
        Self { root, inner }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Reads the projects and the selected project's board again.
    pub fn reload(&self) {
        self.inner.reload();
    }

    /// Where a card's links go (the window supplies it).
    pub fn connect_navigate(&self, navigate: Navigate) {
        *self.inner.navigate.borrow_mut() = Some(navigate);
    }

    /// Makes `project` the one whose board is shown the next time the
    /// section is entered (which reads it).
    pub fn select(&self, project: ProjectId) {
        self.inner.selected.set(Some(project));
    }
}

fn heading_label(text: &str) -> gtk::Label {
    let label = heading(text);
    label.set_hexpand(false);
    label.add_css_class("title-3");
    label
}

impl Inner {
    fn wire(this: &Rc<Self>) {
        this.picker.connect_selected_notify({
            let this = Rc::clone(this);
            move |picker| {
                if this.filling_picker.get() {
                    return;
                }
                let chosen = this
                    .projects
                    .borrow()
                    .get(picker.selected() as usize)
                    .map(|p| p.id);
                if chosen.is_some() && chosen != this.selected.get() {
                    this.selected.set(chosen);
                    this.load_board();
                }
            }
        });
        this.add_column.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.new_column()
        });
        this.add_column.set_sensitive(false);
    }

    // ---- loading -------------------------------------------------------

    fn reload(self: &Rc<Self>) {
        let generation = self.next_generation();
        let this = Rc::clone(self);
        self.ctx.call(
            |services| services.projects.list_projects(ArchiveFilter::ActiveOnly),
            move |result| {
                if this.generation.get() != generation {
                    return;
                }
                match result {
                    Ok(projects) => this.apply_projects(projects),
                    Err(error) => this.state.show_error(&user_message(&error)),
                }
            },
        );
    }

    fn next_generation(&self) -> u64 {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        generation
    }

    fn apply_projects(self: &Rc<Self>, projects: Vec<Project>) {
        if projects.is_empty() {
            self.selected.set(None);
            *self.loaded.borrow_mut() = None;
            self.add_column.set_sensitive(false);
            self.summary.set_text("");
            self.state.show_empty(
                first_available(Section::Board.icon_candidates()),
                "No projects yet",
                "A board belongs to a project. Create a project first, then come back.",
            );
            *self.projects.borrow_mut() = projects;
            return;
        }
        let keep = self
            .selected
            .get()
            .and_then(|id| projects.iter().position(|p| p.id == id));
        let index = keep.unwrap_or(0);
        self.selected.set(Some(projects[index].id));

        let names: Vec<String> = projects.iter().map(|p| p.name.to_string()).collect();
        *self.projects.borrow_mut() = projects;
        self.filling_picker.set(true);
        set_options(&self.picker, &names);
        self.picker.set_selected(u32::try_from(index).unwrap_or(0));
        self.filling_picker.set(false);
        self.load_board();
    }

    fn load_board(self: &Rc<Self>) {
        let Some(project) = self.selected.get() else {
            return;
        };
        let generation = self.next_generation();
        if self.loaded.borrow().is_none() {
            self.state.show_loading();
        }
        let this = Rc::clone(self);
        self.ctx.call(
            move |services| read_board(services, project),
            move |result| {
                if this.generation.get() != generation {
                    return; // a newer load superseded this one
                }
                match result {
                    Ok(loaded) => {
                        *this.loaded.borrow_mut() = Some(loaded);
                        this.render();
                        this.state.show_content();
                    }
                    Err(error) => {
                        *this.loaded.borrow_mut() = None;
                        this.add_column.set_sensitive(false);
                        this.state.show_error(&user_message(&error));
                    }
                }
            },
        );
    }

    /// Runs a change, reports a failure, and reads the board again either way
    /// (on a failure this puts the screen back as it really is).
    fn change<T: Send + 'static>(
        self: &Rc<Self>,
        work: impl FnOnce(&AppServices) -> ApplicationResult<T> + Send + 'static,
        success: &'static str,
    ) {
        let this = Rc::clone(self);
        self.ctx.call(work, move |result| {
            match result {
                Ok(_) if success.is_empty() => {}
                Ok(_) => this.ctx.banner().show_info(success),
                Err(error) => this.ctx.banner().show_error(&user_message(&error)),
            }
            this.load_board();
        });
    }

    // ---- drawing -------------------------------------------------------

    fn render(self: &Rc<Self>) {
        while let Some(child) = self.columns_row.first_child() {
            self.columns_row.remove(&child);
        }
        let loaded = self.loaded.borrow();
        let Some(loaded) = loaded.as_ref() else {
            return;
        };
        self.add_column.set_sensitive(true);
        self.summary.set_text(&board::summary(&loaded.board));
        for column in &loaded.board.columns {
            self.columns_row.append(&self.column_widget(loaded, column));
        }
    }

    fn column_widget(self: &Rc<Self>, loaded: &Loaded, column: &Column) -> gtk::Box {
        let tasks: Vec<&Task> = loaded.board.tasks_in(column.id).collect();
        let name = column.name.to_string();
        let id = column.id;

        let header = self.column_header(loaded, column, tasks.len());

        // Cards are stacked in a plain box so each can be a drop target.
        let list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .margin_start(8)
            .margin_end(8)
            .margin_top(2)
            .margin_bottom(2)
            .valign(gtk::Align::Start)
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        let order: Rc<Vec<TaskId>> = Rc::new(tasks.iter().map(|t| t.id).collect());
        for task in &tasks {
            list.append(&self.card(loaded, task, &order, &scroller));
        }
        let empty = gtk::Label::builder()
            .label(board::empty_column_text())
            .css_classes(["dim-label"])
            .margin_top(6)
            .visible(tasks.is_empty())
            .build();

        let add = gtk::Button::builder()
            .label("Add Task…")
            .css_classes(["flat"])
            .margin_start(8)
            .margin_end(8)
            .margin_bottom(8)
            .build();
        add.update_property(&[gtk::accessible::Property::Label(&format!(
            "Add a task to {name}"
        ))]);
        add.connect_clicked({
            let this = Rc::clone(self);
            move |_| this.new_task(id)
        });

        let column_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .width_request(COLUMN_WIDTH)
            .css_classes(["kanban-column"])
            .build();
        column_box.append(&header);
        column_box.append(&empty);
        column_box.append(&scroller);
        column_box.append(&add);

        self.make_draggable(&header, &column_box, Dragged::Column(id));
        self.accept_drops_on_column(&column_box, id, &scroller, &order);
        column_box
    }

    /// The column's title row: name, task count and the column menu.
    fn column_header(self: &Rc<Self>, loaded: &Loaded, column: &Column, tasks: usize) -> gtk::Box {
        let name = column.name.to_string();
        let id = column.id;
        let title = gtk::Label::builder()
            .label(&name)
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(pango::EllipsizeMode::End)
            .css_classes(["heading"])
            .build();
        let count = gtk::Label::builder()
            .label(board::task_count(tasks))
            .css_classes(["dim-label", "caption"])
            .build();
        let moves = column_moves(&loaded.board.columns, id);
        let position = loaded
            .board
            .columns
            .iter()
            .position(|c| c.id == id)
            .unwrap_or(0);
        let menu = menu_button(
            &format!("Column “{name}”"),
            vec![
                Entry::item("Rename…", {
                    let this = Rc::clone(self);
                    move || this.rename_column(id)
                }),
                Entry::only_if("Move left", moves.left, {
                    let this = Rc::clone(self);
                    move || this.move_column(id, position.saturating_sub(1))
                }),
                Entry::only_if("Move right", moves.right, {
                    let this = Rc::clone(self);
                    move || this.move_column(id, position + 1)
                }),
                Entry::Separator,
                Entry::item("Delete Column…", {
                    let this = Rc::clone(self);
                    move || this.confirm_delete_column(id)
                }),
            ],
        );
        let header = gtk::Box::builder()
            .spacing(6)
            .margin_top(8)
            .margin_start(10)
            .margin_end(6)
            .build();
        header.append(&title);
        header.append(&count);
        header.append(&menu);
        header
    }

    fn card(
        self: &Rc<Self>,
        loaded: &Loaded,
        task: &Task,
        order: &Rc<Vec<TaskId>>,
        column_scroller: &gtk::ScrolledWindow,
    ) -> gtk::Box {
        let id = task.id;
        let title = task.title.to_string();
        let moves = card_moves(&loaded.board, id);
        let (up, down) = moves.as_ref().map_or((false, false), |m| (m.up, m.down));
        let position = order.iter().position(|t| *t == id).unwrap_or(0);
        let column = task.column;

        let mut items = vec![
            Entry::item("Edit…", {
                let this = Rc::clone(self);
                move || this.edit_task(id)
            }),
            Entry::Separator,
            Entry::only_if("Move up", up, {
                let this = Rc::clone(self);
                move || this.move_task(id, column, position.saturating_sub(1))
            }),
            Entry::only_if("Move down", down, {
                let this = Rc::clone(self);
                move || this.move_task(id, column, position + 1)
            }),
        ];
        for (target, name) in moves.map(|m| m.to_columns).unwrap_or_default() {
            items.push(Entry::item(format!("Move to {name}"), {
                let this = Rc::clone(self);
                move || this.move_task(id, target, usize::MAX)
            }));
        }
        items.push(Entry::Separator);
        items.push(Entry::item("Delete…", {
            let this = Rc::clone(self);
            move || this.confirm_delete_task(id)
        }));

        let title_label = gtk::Label::builder()
            .label(&title)
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .hexpand(true)
            .build();
        let top = gtk::Box::builder().spacing(4).build();
        top.append(&title_label);
        top.append(&menu_button(&format!("Task “{title}”"), items));

        let card = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .css_classes(["kanban-card"])
            .build();
        card.append(&top);
        let detail = board::card_detail(task);
        if !detail.is_empty() {
            card.append(
                &gtk::Label::builder()
                    .label(detail)
                    .xalign(0.0)
                    .wrap(true)
                    .css_classes(["dim-label", "caption"])
                    .build(),
            );
        }
        for link in card_links(task, &loaded.names) {
            card.append(&self.link_button(&link));
        }

        self.make_draggable(&card, &card, Dragged::Task(id));
        self.accept_drops_on_card(&card, id, column, order, column_scroller);
        card
    }

    // ---- drag and drop -------------------------------------------------
    //
    // The menus stay the keyboard way to do everything; dragging is the
    // pointer way. Only what the board itself started dragging is accepted.

    /// Lets `handle` be dragged, standing for `what`. `visual` is the widget
    /// shown as the drag picture and dimmed while it is dragged.
    fn make_draggable(
        self: &Rc<Self>,
        handle: &impl IsA<gtk::Widget>,
        visual: &(impl IsA<gtk::Widget> + Clone),
        what: Dragged,
    ) {
        let source = gtk::DragSource::builder()
            .actions(gdk::DragAction::MOVE)
            .build();
        // The content is a fixed word: an outside program that accepts text
        // gets nothing it could use, and the board never reads it back.
        source.connect_prepare(|_, _, _| {
            Some(gdk::ContentProvider::for_value(
                &"devledger-board".to_value(),
            ))
        });
        source.connect_drag_begin({
            let this = Rc::clone(self);
            let visual = visual.clone();
            move |source, _| {
                this.dragging.set(Some(what));
                let picture = gtk::WidgetPaintable::new(Some(&visual));
                source.set_icon(Some(&picture), 16, 16);
                visual.add_css_class("dragging");
            }
        });
        source.connect_drag_end({
            let this = Rc::clone(self);
            let visual = visual.clone();
            move |_, _, _| {
                this.dragging.set(None);
                visual.remove_css_class("dragging");
            }
        });
        handle.add_controller(source);
    }

    /// Scrolls the column scroller and, if given, a column's own scroller
    /// while something is dragged near their edges.
    fn follow_drag(
        &self,
        over: &gtk::Widget,
        x: f64,
        y: f64,
        column_scroller: Option<&gtk::ScrolledWindow>,
    ) {
        // Pixel offsets are tiny, so narrowing to the f32 GTK uses loses nothing.
        #[allow(clippy::cast_possible_truncation)]
        let point = |inside: &gtk::ScrolledWindow| {
            over.compute_point(inside, &graphene::Point::new(x as f32, y as f32))
        };
        if let Some(p) = point(&self.columns_scroller) {
            let delta = board::edge_scroll_delta(
                f64::from(p.x()),
                f64::from(self.columns_scroller.width()),
            );
            if delta != 0.0 {
                let adjustment = self.columns_scroller.hadjustment();
                adjustment.set_value(adjustment.value() + delta);
            }
        }
        if let Some(inside) = column_scroller {
            if let Some(p) = point(inside) {
                let delta = board::edge_scroll_delta(f64::from(p.y()), f64::from(inside.height()));
                if delta != 0.0 {
                    let adjustment = inside.vadjustment();
                    adjustment.set_value(adjustment.value() + delta);
                }
            }
        }
    }

    fn drop_target(
        self: &Rc<Self>,
        accepts: impl Fn(Dragged) -> bool + 'static,
    ) -> gtk::DropTarget {
        let target = gtk::DropTarget::new(String::static_type(), gdk::DragAction::MOVE);
        // Only a drag the board started is accepted, and only if `accepts` says so.
        target.connect_accept({
            let this = Rc::clone(self);
            move |_, _| this.dragging.get().is_some_and(&accepts)
        });
        target
    }

    /// A card takes another card dropped before or after it.
    fn accept_drops_on_card(
        self: &Rc<Self>,
        card: &gtk::Box,
        over: TaskId,
        column: ColumnId,
        order: &Rc<Vec<TaskId>>,
        column_scroller: &gtk::ScrolledWindow,
    ) {
        let target = self.drop_target(|dragged| matches!(dragged, Dragged::Task(_)));
        target.connect_motion({
            let this = Rc::clone(self);
            let card = card.clone();
            let column_scroller = column_scroller.clone();
            move |_, x, y| {
                let after = board::is_far_half(y, f64::from(card.height()));
                mark(
                    &card,
                    CARD_MARKERS,
                    Some(if after { "drop-after" } else { "drop-before" }),
                );
                this.follow_drag(card.upcast_ref(), x, y, Some(&column_scroller));
                gdk::DragAction::MOVE
            }
        });
        target.connect_leave({
            let card = card.clone();
            move |_| mark(&card, CARD_MARKERS, None)
        });
        target.connect_drop({
            let this = Rc::clone(self);
            let card = card.clone();
            let order = Rc::clone(order);
            move |_, _, _, y| {
                mark(&card, CARD_MARKERS, None);
                let Some(Dragged::Task(dragged)) = this.dragging.get() else {
                    return false;
                };
                let after = board::is_far_half(y, f64::from(card.height()));
                if let Some(index) = board::drop_index(&order, dragged, over, after) {
                    this.move_task(dragged, column, index);
                }
                true
            }
        });
        card.add_controller(target);
    }

    /// A column takes a card dropped on its empty part (it goes last), and
    /// another column dropped before or after it.
    fn accept_drops_on_column(
        self: &Rc<Self>,
        column_box: &gtk::Box,
        over: ColumnId,
        column_scroller: &gtk::ScrolledWindow,
        order: &Rc<Vec<TaskId>>,
    ) {
        let target = self.drop_target(|_| true);
        target.connect_motion({
            let this = Rc::clone(self);
            let column_box = column_box.clone();
            let column_scroller = column_scroller.clone();
            move |_, x, y| {
                let marker = match this.dragging.get() {
                    Some(Dragged::Column(dragged)) if dragged != over => {
                        let after = board::is_far_half(x, f64::from(column_box.width()));
                        Some(if after { "drop-right" } else { "drop-left" })
                    }
                    Some(Dragged::Task(_)) => Some("drop-into"),
                    _ => None,
                };
                mark(&column_box, COLUMN_MARKERS, marker);
                this.follow_drag(column_box.upcast_ref(), x, y, Some(&column_scroller));
                gdk::DragAction::MOVE
            }
        });
        target.connect_leave({
            let column_box = column_box.clone();
            move |_| mark(&column_box, COLUMN_MARKERS, None)
        });
        target.connect_drop({
            let this = Rc::clone(self);
            let column_box = column_box.clone();
            let order = Rc::clone(order);
            move |_, _, x, _| {
                mark(&column_box, COLUMN_MARKERS, None);
                match this.dragging.get() {
                    Some(Dragged::Task(dragged)) => {
                        if let Some(index) = board::drop_at_end(&order, dragged) {
                            this.move_task(dragged, over, index);
                        }
                        true
                    }
                    Some(Dragged::Column(dragged)) => {
                        let after = board::is_far_half(x, f64::from(column_box.width()));
                        let ids = this.column_ids();
                        if let Some(index) = board::drop_index(&ids, dragged, over, after) {
                            this.move_column(dragged, index);
                        }
                        true
                    }
                    None => false,
                }
            }
        });
        column_box.add_controller(target);
    }

    fn column_ids(&self) -> Vec<ColumnId> {
        self.loaded
            .borrow()
            .as_ref()
            .map(|l| l.board.columns.iter().map(|c| c.id).collect())
            .unwrap_or_default()
    }

    fn link_button(&self, link: &CardLink) -> gtk::Button {
        let label = gtk::Label::builder()
            .label(&link.label)
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::Middle)
            .css_classes(["caption"])
            .build();
        let button = gtk::Button::builder()
            .child(&label)
            .css_classes(["flat"])
            .halign(gtk::Align::Start)
            .tooltip_text(&link.label)
            .build();
        let target = link.target;
        let navigate = self.navigate.borrow().clone();
        button.connect_clicked(move |_| {
            if let Some(navigate) = &navigate {
                navigate(target);
            }
        });
        button
    }

    // ---- columns -------------------------------------------------------

    fn new_column(self: &Rc<Self>) {
        let Some(project) = self.selected.get() else {
            return;
        };
        self.column_form("New Column", "Add", String::new(), move |name| {
            move |services: &AppServices| services.kanban.add_column(project, &name).map(|_| ())
        });
    }

    fn rename_column(self: &Rc<Self>, id: ColumnId) {
        let Some(current) = self.column_name(id) else {
            return;
        };
        self.column_form("Rename Column", "Save", current, move |name| {
            move |services: &AppServices| services.kanban.rename_column(id, &name).map(|_| ())
        });
    }

    fn column_name(&self, id: ColumnId) -> Option<String> {
        let loaded = self.loaded.borrow();
        let loaded = loaded.as_ref()?;
        loaded
            .board
            .columns
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.to_string())
    }

    /// A one-field form; `make` turns the typed name into the work to run.
    fn column_form<W>(
        self: &Rc<Self>,
        title: &'static str,
        submit: &'static str,
        initial: String,
        make: impl Fn(String) -> W + 'static,
    ) where
        W: FnOnce(&AppServices) -> ApplicationResult<()> + Send + 'static,
    {
        let spec = FormSpec {
            title,
            submit_label: submit,
            fields: vec![FieldSpec::single_line("Name", initial)],
        };
        let this = Rc::clone(self);
        present_form(
            parent_window(&self.root).as_ref(),
            &spec,
            move |values, completion| {
                let work = make(values[0].clone());
                let this = Rc::clone(&this);
                this.ctx.clone().call(work, move |result| match result {
                    Ok(()) => {
                        completion.success();
                        this.load_board();
                    }
                    Err(error) => completion.failure(&user_message(&error)),
                });
            },
        );
    }

    fn move_column(self: &Rc<Self>, id: ColumnId, index: usize) {
        self.change(move |services| services.kanban.move_column(id, index), "");
    }

    fn confirm_delete_column(self: &Rc<Self>, id: ColumnId) {
        let Some(name) = self.column_name(id) else {
            return;
        };
        let this = Rc::clone(self);
        self.confirm(
            "Delete this column?",
            &format!("The column “{name}” will be deleted. Only an empty column can be."),
            move || {
                this.change(
                    move |services| services.kanban.delete_column(id),
                    "Column deleted.",
                );
            },
        );
    }

    // ---- tasks ---------------------------------------------------------

    fn find_task(&self, id: TaskId) -> Option<Task> {
        let loaded = self.loaded.borrow();
        loaded
            .as_ref()?
            .board
            .tasks
            .iter()
            .find(|t| t.id == id)
            .cloned()
    }

    fn move_task(self: &Rc<Self>, id: TaskId, column: ColumnId, index: usize) {
        self.change(
            move |services| services.kanban.move_task(id, column, index),
            "",
        );
    }

    fn confirm_delete_task(self: &Rc<Self>, id: TaskId) {
        let Some(task) = self.find_task(id) else {
            return;
        };
        let this = Rc::clone(self);
        self.confirm(
            "Delete this task?",
            &format!("“{}” will be deleted. This cannot be undone.", task.title),
            move || {
                this.change(
                    move |services| services.kanban.delete_task(id),
                    "Task deleted.",
                );
            },
        );
    }

    fn confirm(self: &Rc<Self>, message: &str, detail: &str, on_confirm: impl Fn() + 'static) {
        let dialog = gtk::AlertDialog::builder()
            .message(message)
            .detail(detail)
            .buttons(["Cancel", "Delete"])
            .cancel_button(0)
            .default_button(0)
            .modal(true)
            .build();
        dialog.choose(
            parent_window(&self.root).as_ref(),
            gio::Cancellable::NONE,
            move |answer| {
                if answer.is_ok_and(|button| button == 1) {
                    on_confirm();
                }
            },
        );
    }

    fn new_task(self: &Rc<Self>, column: ColumnId) {
        let Some(project) = self.selected.get() else {
            return;
        };
        let this = Rc::clone(self);
        self.with_form(project, TaskInput::default(), move |form| {
            this.present_task_form(
                "New Task",
                "Add",
                TaskInput::default(),
                form,
                move |input| {
                    move |services: &AppServices| {
                        services.kanban.add_task(column, &input).map(|_| ())
                    }
                },
            );
        });
    }

    fn edit_task(self: &Rc<Self>, id: TaskId) {
        let (Some(project), Some(task)) = (self.selected.get(), self.find_task(id)) else {
            return;
        };
        let original = task.to_input();
        let this = Rc::clone(self);
        self.with_form(project, original.clone(), move |form| {
            this.present_task_form("Edit Task", "Save", original, form, move |input| {
                move |services: &AppServices| services.kanban.update_task(id, &input).map(|_| ())
            });
        });
    }

    /// Reads what the form's drop-downs offer, then calls `done` with the
    /// form. If the lookup fails the form is still shown, without drop-downs
    /// (except any link the task already has, which is kept).
    fn with_form(
        self: &Rc<Self>,
        project: ProjectId,
        current: TaskInput,
        done: impl FnOnce(TaskForm) + 'static,
    ) {
        let names = self
            .loaded
            .borrow()
            .as_ref()
            .map(|l| l.names.clone())
            .unwrap_or_default();
        self.ctx.call(
            move |services| read_choices(services, project),
            move |result| {
                let form = match result {
                    Ok(data) => {
                        let ids: Vec<RepositoryId> =
                            data.repositories.iter().map(|(id, _)| *id).collect();
                        let entries =
                            board::entry_items(&data.entries, project, &ids, &format::timestamp);
                        let decisions = board::decision_items(&data.decisions, project);
                        TaskForm::new(&data.repositories, &entries, &decisions, &current, &names)
                    }
                    Err(error) => {
                        tracing::warn!(%error, "could not list what a task can link to");
                        TaskForm::new(&[], &[], &[], &current, &names)
                    }
                };
                done(form);
            },
        );
    }

    fn present_task_form<W>(
        self: &Rc<Self>,
        title: &'static str,
        submit: &'static str,
        original: TaskInput,
        form: TaskForm,
        make: impl Fn(TaskInput) -> W + 'static,
    ) where
        W: FnOnce(&AppServices) -> ApplicationResult<()> + Send + 'static,
    {
        let spec = FormSpec {
            title,
            submit_label: submit,
            fields: form.fields(&original),
        };
        let this = Rc::clone(self);
        present_form(
            parent_window(&self.root).as_ref(),
            &spec,
            move |values, completion| {
                let input = form.read(&values, &original);
                let work = make(input);
                let this = Rc::clone(&this);
                this.ctx.clone().call(work, move |result| match result {
                    Ok(()) => {
                        completion.success();
                        this.load_board();
                    }
                    Err(error) => completion.failure(&user_message(&error)),
                });
            },
        );
    }
}

/// Reads a project's board and the names its cards' links need. A name that
/// cannot be read is left out (the card then shows a plain word).
fn read_board(services: &AppServices, project: ProjectId) -> ApplicationResult<Loaded> {
    let board = services.kanban.board(project)?;
    let mut names = LinkNames::default();
    for task in &board.tasks {
        if let Some(id) = task.repository {
            if let MapEntry::Vacant(slot) = names.repositories.entry(id) {
                if let Ok(repository) = services.repositories.get_repository(id) {
                    slot.insert(repository.name.to_string());
                }
            }
        }
        if let Some(id) = task.journal_entry {
            if let MapEntry::Vacant(slot) = names.entries.entry(id) {
                if let Ok(Some(entry)) = services.journal.get(id) {
                    slot.insert(entry.title.to_string());
                }
            }
        }
        if let Some(id) = task.decision {
            if let MapEntry::Vacant(slot) = names.decisions.entry(id) {
                if let Ok(Some(decision)) = services.decisions.get(id) {
                    slot.insert(decision_label(&decision));
                }
            }
        }
    }
    Ok(Loaded { board, names })
}

fn read_choices(services: &AppServices, project: ProjectId) -> ApplicationResult<ChoiceData> {
    let repositories = services
        .projects
        .project_repositories(project)?
        .into_iter()
        .map(|linked| (linked.repository.id, linked.repository.name.to_string()))
        .collect();
    Ok(ChoiceData {
        repositories,
        entries: services.journal.list()?,
        decisions: services.decisions.list()?,
    })
}

/// A "more" button that opens a popover of flat buttons. `None` entries are
/// separators. Disabled entries are shown greyed out.
fn menu_button(subject: &str, items: Vec<Entry>) -> gtk::MenuButton {
    let list = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .build();
    let popover = gtk::Popover::builder().child(&list).build();
    for item in items {
        let Entry::Item(item) = item else {
            list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            continue;
        };
        let label = gtk::Label::builder().label(&item.label).xalign(0.0).build();
        let button = gtk::Button::builder()
            .child(&label)
            .css_classes(["flat"])
            .sensitive(item.enabled)
            .build();
        let action = item.action;
        button.connect_clicked({
            let popover = popover.clone();
            move |_| {
                popover.popdown();
                action();
            }
        });
        list.append(&button);
    }
    let button = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .popover(&popover)
        .valign(gtk::Align::Start)
        .tooltip_text("Actions")
        .css_classes(["flat"])
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&format!(
        "Actions for {subject}"
    ))]);
    button
}

const CARD_MARKERS: &[&str] = &["drop-before", "drop-after"];
const COLUMN_MARKERS: &[&str] = &["drop-into", "drop-left", "drop-right"];

/// Shows where a drop would land: removes every marker class from `widget`
/// and adds `active`, if any. Its other classes (such as `dragging`) stay.
fn mark(widget: &impl IsA<gtk::Widget>, markers: &[&str], active: Option<&str>) {
    for marker in markers {
        widget.remove_css_class(marker);
    }
    if let Some(active) = active {
        widget.add_css_class(active);
    }
}
