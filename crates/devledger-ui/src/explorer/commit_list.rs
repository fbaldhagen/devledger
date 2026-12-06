//! The commit graph and list: one virtualised drawing surface.
//!
//! Only the visible rows are drawn, so a 100,000-commit history costs the
//! same as a 100-commit one. The surface has its own scrollbar (a normal
//! scrolled window would ask Cairo for a gigantic surface). Rows have a fixed
//! height so graph lines connect seamlessly from one row to the next.
//!
//! This widget knows nothing about Git: it draws a [`CommitGraph`] it is given.
//! What each row looks like is decided by [`super::geometry`] and
//! [`super::palette`], which are unit-tested without a display.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    clippy::too_many_arguments
)] // pixel arithmetic on bounded values

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use devledger_domain::git::graph::CommitGraph;
use devledger_domain::git::{CommitId, CommitSummary, RefKind};
use gtk4 as gtk;
use gtk4::cairo;
use gtk4::prelude::*;
use gtk4::{gdk, glib, pango};

use super::geometry::{
    GRAPH_PADDING, GraphMetrics, MIN_ROW_HEIGHT, graph_metrics, node_radius, row_height, shapes,
};
use super::palette::{self, Rgb};
use super::text::commit_tooltip;
use crate::format;

const AUTHOR_WIDTH: f64 = 120.0;
const DATE_WIDTH: f64 = 112.0;
/// The subject keeps at least this much room; the author and date columns
/// are dropped (author first) rather than squeezing it.
const MIN_SUBJECT_WIDTH: f64 = 240.0;
const COLUMN_GAP: f64 = 12.0;
/// Ask for more history when this many rows from the end.
const NEAR_END_ROWS: f64 = 80.0;
const MAX_PILLS: usize = 3;

/// A branch or tag label drawn next to a commit.
#[derive(Debug, Clone)]
pub struct Decoration {
    pub text: String,
    pub kind: RefKind,
    pub is_head: bool,
}

type Callback<T> = RefCell<Option<Rc<dyn Fn(T)>>>;

struct Inner {
    area: gtk::DrawingArea,
    adjustment: gtk::Adjustment,
    graph: RefCell<CommitGraph>,
    selected: Cell<Option<usize>>,
    decorations: RefCell<HashMap<CommitId, Vec<Decoration>>>,
    head_commit: RefCell<Option<CommitId>>,
    has_more: Cell<bool>,
    /// Height of every row, following the font; see [`row_height`].
    row_height: Cell<f64>,
    on_select: Callback<usize>,
    on_near_end: Callback<()>,
}

/// Scrollable, selectable commit graph.
pub struct CommitList {
    root: gtk::Box,
    inner: Rc<Inner>,
}

impl CommitList {
    #[must_use]
    pub fn new() -> Self {
        let area = gtk::DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .focusable(true)
            .accessible_role(gtk::AccessibleRole::List)
            .build();
        area.update_property(&[gtk::accessible::Property::Label("Commit history")]);
        let adjustment = gtk::Adjustment::new(
            0.0,
            0.0,
            1.0,
            MIN_ROW_HEIGHT * 3.0,
            MIN_ROW_HEIGHT * 10.0,
            1.0,
        );
        let scrollbar = gtk::Scrollbar::builder()
            .orientation(gtk::Orientation::Vertical)
            .adjustment(&adjustment)
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .build();
        root.append(&area);
        root.append(&scrollbar);

        let inner = Rc::new(Inner {
            area: area.clone(),
            adjustment: adjustment.clone(),
            graph: RefCell::new(CommitGraph::new()),
            selected: Cell::new(None),
            decorations: RefCell::new(HashMap::new()),
            head_commit: RefCell::new(None),
            has_more: Cell::new(false),
            row_height: Cell::new(MIN_ROW_HEIGHT),
            on_select: RefCell::new(None),
            on_near_end: RefCell::new(None),
        });
        Inner::wire(&inner);
        Self { root, inner }
    }

    #[must_use]
    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    pub fn grab_focus(&self) {
        self.inner.area.grab_focus();
    }

    /// Adds the next page. `has_more` says whether older history remains.
    pub fn append(&self, page: Vec<CommitSummary>, has_more: bool) {
        self.inner.graph.borrow_mut().append(page);
        self.inner.has_more.set(has_more);
        self.inner.refresh();
    }

    pub fn clear(&self) {
        *self.inner.graph.borrow_mut() = CommitGraph::new();
        self.inner.selected.set(None);
        self.inner.has_more.set(false);
        self.inner.adjustment.set_value(0.0);
        self.inner.refresh();
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.inner.graph.borrow().len()
    }

    #[must_use]
    pub fn selected_commit(&self) -> Option<CommitSummary> {
        let index = self.inner.selected.get()?;
        self.inner.graph.borrow().commits().get(index).cloned()
    }

    pub fn select_first(&self) {
        if self.len() > 0 {
            self.inner.select(0, true);
        }
    }

    /// Selects a loaded commit by id. Returns `false` if it is not loaded.
    pub fn select_id(&self, id: &CommitId) -> bool {
        let index = self
            .inner
            .graph
            .borrow()
            .commits()
            .iter()
            .position(|c| c.id == *id);
        match index {
            Some(index) => {
                self.inner.select(index, true);
                true
            }
            None => false,
        }
    }

    pub fn set_decorations(
        &self,
        decorations: HashMap<CommitId, Vec<Decoration>>,
        head: Option<CommitId>,
    ) {
        *self.inner.decorations.borrow_mut() = decorations;
        *self.inner.head_commit.borrow_mut() = head;
        self.inner.area.queue_draw();
    }

    pub fn connect_selected(&self, f: impl Fn(usize) + 'static) {
        *self.inner.on_select.borrow_mut() = Some(Rc::new(f));
    }

    pub fn connect_near_end(&self, f: impl Fn() + 'static) {
        *self.inner.on_near_end.borrow_mut() = Some(Rc::new(move |()| f()));
    }
}

impl Default for CommitList {
    fn default() -> Self {
        Self::new()
    }
}

impl Inner {
    fn wire(this: &Rc<Self>) {
        this.area.set_draw_func({
            let this = Rc::clone(this);
            move |area, cr, width, height| this.draw(area, cr, f64::from(width), f64::from(height))
        });
        this.area.connect_resize({
            let this = Rc::clone(this);
            move |_, _, _| this.refresh()
        });
        // A new system font or text size changes how tall a row must be.
        if let Some(settings) = gtk::Settings::default() {
            for property in ["gtk-font-name", "gtk-xft-dpi"] {
                let weak = Rc::downgrade(this);
                settings.connect_notify_local(Some(property), move |_, _| {
                    if let Some(this) = weak.upgrade() {
                        this.refresh();
                    }
                });
            }
        }

        // Hover tip: the whole subject and every reference, because the row
        // truncates both.
        this.area.set_has_tooltip(true);
        this.area.connect_query_tooltip({
            let this = Rc::clone(this);
            move |_, _x, y, _keyboard, tooltip| this.fill_tooltip(f64::from(y), tooltip)
        });
        this.adjustment.connect_value_changed({
            let this = Rc::clone(this);
            move |_| {
                this.area.queue_draw();
                this.check_near_end();
            }
        });

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        scroll.connect_scroll({
            let this = Rc::clone(this);
            move |_, _dx, dy| {
                let adjustment = &this.adjustment;
                adjustment.set_value(adjustment.value() + dy * this.row_height.get() * 3.0);
                glib::Propagation::Stop
            }
        });
        this.area.add_controller(scroll);

        let click = gtk::GestureClick::builder()
            .button(gdk::BUTTON_PRIMARY)
            .build();
        click.connect_pressed({
            let this = Rc::clone(this);
            move |_, _, _, y| {
                this.area.grab_focus();
                if let Some(index) = this.row_at(y) {
                    this.select(index, true);
                }
            }
        });
        this.area.add_controller(click);

        let context = gtk::GestureClick::builder()
            .button(gdk::BUTTON_SECONDARY)
            .build();
        context.connect_pressed({
            let this = Rc::clone(this);
            move |_, _, x, y| {
                this.area.grab_focus();
                if let Some(index) = this.row_at(y) {
                    this.select(index, true);
                    this.show_menu(x, y);
                }
            }
        });
        this.area.add_controller(context);

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed({
            let this = Rc::clone(this);
            move |_, key, _, state| this.on_key(key, state)
        });
        this.area.add_controller(keys);
    }

    // ---------------------------------------------------------- state

    /// Row height for the current font. Called whenever the font may have
    /// changed (theme or text-size change) and before the scroll range is set.
    fn measure_row_height(&self) -> f64 {
        let layout = self.area.create_pango_layout(Some("Ag"));
        row_height(layout.pixel_size().1)
    }

    fn refresh(&self) {
        let rows = self.graph.borrow().len() as f64;
        let height = f64::from(self.area.height()).max(1.0);
        let previous = self.row_height.get();
        let row = self.measure_row_height();
        // Keep the same commit at the top when the row height changes.
        let top_row = self.adjustment.value() / previous;
        self.row_height.set(row);
        let upper = (rows * row).max(height);
        let wanted = if (row - previous).abs() > f64::EPSILON {
            top_row * row
        } else {
            self.adjustment.value()
        };
        let value = wanted.min((upper - height).max(0.0));
        self.adjustment
            .configure(value, 0.0, upper, row * 3.0, height * 0.9, height);
        self.area.queue_draw();
        self.check_near_end();
    }

    fn check_near_end(&self) {
        if !self.has_more.get() {
            return;
        }
        let bottom = self.adjustment.value() + self.adjustment.page_size();
        if bottom >= self.adjustment.upper() - NEAR_END_ROWS * self.row_height.get() {
            let callback = self.on_near_end.borrow().clone();
            if let Some(callback) = callback {
                callback(());
            }
        }
    }

    fn fill_tooltip(&self, y: f64, tooltip: &gtk::Tooltip) -> bool {
        let Some(index) = self.row_at(y) else {
            return false;
        };
        let graph = self.graph.borrow();
        let Some(commit) = graph.commits().get(index) else {
            return false;
        };
        let metrics = graph_metrics(graph.widest(), f64::from(self.area.width()));
        let folded = graph
            .rows()
            .get(index)
            .map_or(0, |row| row.width.saturating_sub(metrics.lane_cap));
        let references: Vec<String> = self
            .decorations
            .borrow()
            .get(&commit.id)
            .map(|labels| labels.iter().map(|d| d.text.clone()).collect())
            .unwrap_or_default();
        tooltip.set_text(Some(&commit_tooltip(
            &commit.subject,
            commit.id.short(),
            &commit.author_name,
            &format::timestamp(commit.authored_at),
            &references,
            folded,
        )));
        // Stay put while the pointer moves within this row.
        let row = self.row_height.get();
        let top = index as f64 * row - self.adjustment.value();
        tooltip.set_tip_area(&gdk::Rectangle::new(
            0,
            top as i32,
            self.area.width(),
            row as i32,
        ));
        true
    }

    fn row_at(&self, y: f64) -> Option<usize> {
        let index = ((y + self.adjustment.value()) / self.row_height.get()).floor();
        (index >= 0.0 && (index as usize) < self.graph.borrow().len()).then_some(index as usize)
    }

    fn select(&self, index: usize, notify: bool) {
        if index >= self.graph.borrow().len() {
            return;
        }
        self.selected.set(Some(index));
        self.ensure_visible(index);
        self.area.queue_draw();
        if notify {
            let callback = self.on_select.borrow().clone();
            if let Some(callback) = callback {
                callback(index);
            }
        }
    }

    fn ensure_visible(&self, index: usize) {
        let row = self.row_height.get();
        let top = index as f64 * row;
        let bottom = top + row;
        let (value, page) = (self.adjustment.value(), self.adjustment.page_size());
        if top < value {
            self.adjustment.set_value(top);
        } else if bottom > value + page {
            self.adjustment.set_value(bottom - page);
        }
    }

    fn on_key(&self, key: gdk::Key, state: gdk::ModifierType) -> glib::Propagation {
        let len = self.graph.borrow().len();
        if len == 0 {
            return glib::Propagation::Proceed;
        }
        let current = self.selected.get();
        let page_rows =
            ((self.adjustment.page_size() / self.row_height.get()).floor() as usize).max(1);
        let target = match key {
            gdk::Key::Down => Some(current.map_or(0, |c| (c + 1).min(len - 1))),
            gdk::Key::Up => Some(current.map_or(0, |c| c.saturating_sub(1))),
            gdk::Key::Page_Down => Some(current.map_or(0, |c| (c + page_rows).min(len - 1))),
            gdk::Key::Page_Up => Some(current.map_or(0, |c| c.saturating_sub(page_rows))),
            gdk::Key::Home => Some(0),
            gdk::Key::End => Some(len - 1),
            gdk::Key::c if state.contains(gdk::ModifierType::CONTROL_MASK) => {
                self.copy_selected_hash();
                return glib::Propagation::Stop;
            }
            _ => None,
        };
        match target {
            Some(index) => {
                self.select(index, true);
                glib::Propagation::Stop
            }
            None => glib::Propagation::Proceed,
        }
    }

    fn copy_selected_hash(&self) {
        if let Some(index) = self.selected.get() {
            if let Some(commit) = self.graph.borrow().commits().get(index) {
                self.area.clipboard().set_text(commit.id.as_str());
            }
        }
    }

    fn copy_selected_subject(&self) {
        if let Some(index) = self.selected.get() {
            if let Some(commit) = self.graph.borrow().commits().get(index) {
                self.area.clipboard().set_text(&commit.subject);
            }
        }
    }

    fn show_menu(self: &Rc<Self>, x: f64, y: f64) {
        let popover = gtk::Popover::builder().has_arrow(false).build();
        let menu = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        let hash = gtk::Button::builder()
            .label("Copy Commit Hash")
            .css_classes(["flat"])
            .build();
        let subject = gtk::Button::builder()
            .label("Copy Subject")
            .css_classes(["flat"])
            .build();
        hash.connect_clicked({
            let (this, popover) = (Rc::clone(self), popover.clone());
            move |_| {
                this.copy_selected_hash();
                popover.popdown();
            }
        });
        subject.connect_clicked({
            let (this, popover) = (Rc::clone(self), popover.clone());
            move |_| {
                this.copy_selected_subject();
                popover.popdown();
            }
        });
        menu.append(&hash);
        menu.append(&subject);
        popover.set_child(Some(&menu));
        popover.set_parent(&self.area);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        // The popover is created per use; release it once it closes.
        popover.connect_closed(|popover| {
            let popover = popover.clone();
            glib::idle_add_local_once(move || popover.unparent());
        });
        popover.popup();
    }

    // -------------------------------------------------------- drawing

    fn draw(&self, area: &gtk::DrawingArea, cr: &cairo::Context, width: f64, height: f64) {
        let graph = self.graph.borrow();
        if graph.is_empty() {
            return;
        }
        let colors = Colors::lookup(area);
        let offset = self.adjustment.value();
        let row_h = self.row_height.get();
        let first = (offset / row_h).floor().max(0.0) as usize;
        let last = (((offset + height) / row_h).ceil().max(0.0) as usize).min(graph.len());

        let metrics = graph_metrics(graph.widest(), width);
        let graph_width = metrics.width;
        let head = self.head_commit.borrow();
        let decorations = self.decorations.borrow();

        for index in first..last {
            let y = index as f64 * row_h - offset;
            let commit = &graph.commits()[index];
            let selected = self.selected.get() == Some(index);
            if selected {
                cr.set_source_rgb(
                    colors.selected_bg.0,
                    colors.selected_bg.1,
                    colors.selected_bg.2,
                );
                cr.rectangle(0.0, y, width, row_h);
                let _ = cr.fill();
            }
            let row_bg = if selected {
                colors.selected_bg
            } else {
                colors.base
            };
            let text_color = if selected {
                colors.selected_fg
            } else {
                colors.foreground
            };

            draw_graph_row(
                cr,
                &graph.rows()[index],
                commit.is_merge(),
                y,
                row_bg,
                text_color,
                head.as_ref() == Some(&commit.id),
                &metrics,
                row_h,
            );
            Self::draw_texts(
                area,
                cr,
                commit,
                decorations.get(&commit.id),
                y,
                width,
                graph_width,
                text_color,
                row_h,
            );
        }
    }

    fn draw_texts(
        area: &gtk::DrawingArea,
        cr: &cairo::Context,
        commit: &CommitSummary,
        decorations: Option<&Vec<Decoration>>,
        y: f64,
        width: f64,
        graph_width: f64,
        color: Rgb,
        row_h: f64,
    ) {
        let room = width - graph_width - COLUMN_GAP;
        let show_date = room >= MIN_SUBJECT_WIDTH + DATE_WIDTH + COLUMN_GAP;
        let show_author =
            show_date && room >= MIN_SUBJECT_WIDTH + DATE_WIDTH + AUTHOR_WIDTH + 2.0 * COLUMN_GAP;
        let date_x = width - DATE_WIDTH - COLUMN_GAP;
        let author_x = date_x - AUTHOR_WIDTH - COLUMN_GAP;
        let text_end = if show_author {
            author_x - COLUMN_GAP
        } else if show_date {
            date_x - COLUMN_GAP
        } else {
            width - COLUMN_GAP
        };

        let mut x = graph_width;
        let subject_limit = text_end.max(x + 40.0);
        // Labels may use up to half the text area, so the subject stays readable.
        let pill_limit = x + (subject_limit - x) * 0.5;

        if let Some(decorations) = decorations {
            for decoration in decorations.iter().take(MAX_PILLS) {
                if x > pill_limit - 40.0 {
                    break;
                }
                x += draw_pill(area, cr, decoration, x, y, pill_limit - x, color, row_h) + 6.0;
            }
            if decorations.len() > MAX_PILLS {
                let more = format!("+{}", decorations.len() - MAX_PILLS);
                x += draw_text(area, cr, &more, x, y, 40.0, color, 0.6, false, row_h) + 6.0;
            }
        }

        draw_text(
            area,
            cr,
            &commit.subject,
            x,
            y,
            (subject_limit - x).max(20.0),
            color,
            1.0,
            false,
            row_h,
        );
        if show_author {
            draw_text(
                area,
                cr,
                &commit.author_name,
                author_x,
                y,
                AUTHOR_WIDTH,
                color,
                0.65,
                false,
                row_h,
            );
        }
        if show_date {
            let when = format::timestamp(commit.authored_at);
            draw_text(
                area, cr, &when, date_x, y, DATE_WIDTH, color, 0.65, false, row_h,
            );
        }
    }
}

// ------------------------------------------------------------ colours

struct Colors {
    foreground: Rgb,
    base: Rgb,
    selected_bg: Rgb,
    selected_fg: Rgb,
}

impl Colors {
    /// Reads the current theme so the graph follows light and dark modes.
    #[allow(deprecated)] // StyleContext::lookup_color has no replacement for named theme colours
    fn lookup(area: &gtk::DrawingArea) -> Self {
        let fg = area.color();
        let foreground = Rgb(
            f64::from(fg.red()),
            f64::from(fg.green()),
            f64::from(fg.blue()),
        );
        let luminance = 0.2126 * foreground.0 + 0.7152 * foreground.1 + 0.0722 * foreground.2;
        let dark_theme = luminance > 0.5;

        let named = |name: &str, fallback: Rgb| {
            area.style_context()
                .lookup_color(name)
                .map_or(fallback, |c| {
                    Rgb(
                        f64::from(c.red()),
                        f64::from(c.green()),
                        f64::from(c.blue()),
                    )
                })
        };
        let base_fallback = if dark_theme {
            Rgb(0.14, 0.14, 0.14)
        } else {
            Rgb(1.0, 1.0, 1.0)
        };
        Self {
            foreground,
            base: named("theme_base_color", base_fallback),
            selected_bg: named("theme_selected_bg_color", Rgb(0.208, 0.518, 0.894)),
            selected_fg: named("theme_selected_fg_color", Rgb(1.0, 1.0, 1.0)),
        }
    }
}

// ------------------------------------------------------------ drawing helpers

fn lane_x(lane: f64, lane_width: f64) -> f64 {
    GRAPH_PADDING + (lane + 0.5) * lane_width
}

fn set_color(cr: &cairo::Context, color: Rgb, alpha: f64) {
    cr.set_source_rgba(color.0, color.1, color.2, alpha);
}

fn draw_graph_row(
    cr: &cairo::Context,
    row: &devledger_domain::git::graph::GraphRow,
    is_merge: bool,
    y: f64,
    background: Rgb,
    text: Rgb,
    is_head: bool,
    metrics: &GraphMetrics,
    row_h: f64,
) {
    let shapes = shapes(row, is_merge, metrics.lane_cap);
    let graph_width = metrics.width;
    let lane_width = metrics.lane_width;
    let radius = node_radius(lane_width);

    // Clip so nothing bleeds into the text columns.
    let _ = cr.save();
    cr.rectangle(0.0, y, graph_width, row_h);
    cr.clip();

    cr.set_line_width(2.0);
    cr.set_line_cap(cairo::LineCap::Round);
    for line in &shapes.lines {
        set_color(cr, palette::lane_color(line.color), 1.0);
        let (x0, y0) = (lane_x(line.from.lane, lane_width), y + line.from.y * row_h);
        let (x1, y1) = (lane_x(line.to.lane, lane_width), y + line.to.y * row_h);
        cr.move_to(x0, y0);
        if (x0 - x1).abs() < f64::EPSILON {
            cr.line_to(x1, y1);
        } else {
            // A smooth S-curve reads better than a straight diagonal.
            let middle = f64::midpoint(y0, y1);
            cr.curve_to(x0, middle, x1, middle, x1, y1);
        }
        let _ = cr.stroke();
    }

    let center = (lane_x(shapes.node.lane, lane_width), y + row_h / 2.0);
    let color = palette::lane_color(shapes.node.color);
    if shapes.node.hollow {
        // Merge: a ring with the row background showing through.
        set_color(cr, background, 1.0);
        cr.arc(center.0, center.1, radius + 1.0, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();
        set_color(cr, color, 1.0);
        cr.set_line_width(2.0);
        cr.arc(center.0, center.1, radius - 0.5, 0.0, std::f64::consts::TAU);
        let _ = cr.stroke();
    } else {
        set_color(cr, color, 1.0);
        cr.arc(center.0, center.1, radius, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();
    }
    if is_head {
        set_color(cr, text, 0.9);
        cr.set_line_width(1.5);
        cr.arc(center.0, center.1, radius + 3.0, 0.0, std::f64::consts::TAU);
        let _ = cr.stroke();
    }
    let _ = cr.restore();

    if shapes.hidden_lanes > 0 {
        let _ = cr.save();
        // "+N" for lanes that did not fit under the cap.
        cr.select_font_face("sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
        cr.set_font_size(10.0);
        set_color(cr, text, 0.6);
        cr.move_to(graph_width - 24.0, y + row_h / 2.0 + 3.5);
        let _ = cr.show_text(&format!("+{}", shapes.hidden_lanes));
        let _ = cr.restore();
    }
}

fn layout(
    area: &gtk::DrawingArea,
    text: &str,
    max_width: f64,
    scale: f64,
    bold: bool,
    ellipsis: pango::EllipsizeMode,
) -> pango::Layout {
    let layout = area.create_pango_layout(Some(text));
    layout.set_width((max_width * f64::from(pango::SCALE)) as i32);
    layout.set_ellipsize(ellipsis);
    let attributes = pango::AttrList::new();
    if (scale - 1.0).abs() > f64::EPSILON {
        attributes.insert(pango::AttrFloat::new_scale(scale));
    }
    if bold {
        attributes.insert(pango::AttrInt::new_weight(pango::Weight::Bold));
    }
    layout.set_attributes(Some(&attributes));
    layout
}

/// Draws one line of text, vertically centred in the row. Returns its width.
fn draw_text(
    area: &gtk::DrawingArea,
    cr: &cairo::Context,
    text: &str,
    x: f64,
    row_y: f64,
    max_width: f64,
    color: Rgb,
    alpha: f64,
    bold: bool,
    row_h: f64,
) -> f64 {
    let layout = layout(area, text, max_width, 1.0, bold, pango::EllipsizeMode::End);
    let (w, h) = layout.pixel_size();
    set_color(cr, color, alpha);
    cr.move_to(x, row_y + (row_h - f64::from(h)) / 2.0);
    pangocairo::functions::show_layout(cr, &layout);
    f64::from(w)
}

/// Draws a branch/tag label. Returns its total width.
fn draw_pill(
    area: &gtk::DrawingArea,
    cr: &cairo::Context,
    decoration: &Decoration,
    x: f64,
    row_y: f64,
    max_width: f64,
    text_color: Rgb,
    row_h: f64,
) -> f64 {
    let accent = match decoration.kind {
        RefKind::LocalBranch => palette::LOCAL_BRANCH,
        RefKind::RemoteBranch => palette::REMOTE_BRANCH,
        RefKind::Tag => palette::TAG,
    };
    let layout = layout(
        area,
        &decoration.text,
        (max_width - 12.0).max(20.0),
        0.85,
        decoration.is_head,
        // Branch names often differ only at the end; keep both ends visible.
        pango::EllipsizeMode::Middle,
    );
    let (w, h) = layout.pixel_size();
    let (pill_w, pill_h) = (f64::from(w) + 12.0, f64::from(h) + 4.0);
    let top = row_y + (row_h - pill_h) / 2.0;

    rounded_rect(cr, x, top, pill_w, pill_h, 4.0);
    set_color(cr, accent, if decoration.is_head { 0.35 } else { 0.2 });
    let _ = cr.fill_preserve();
    set_color(cr, accent, if decoration.is_head { 1.0 } else { 0.7 });
    cr.set_line_width(1.0);
    let _ = cr.stroke();

    set_color(cr, text_color, 1.0);
    cr.move_to(x + 6.0, top + 2.0);
    pangocairo::functions::show_layout(cr, &layout);
    pill_w
}

#[allow(clippy::many_single_char_names)] // x, y, w, h, r are the conventional names
fn rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    use std::f64::consts::FRAC_PI_2;
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, 2.0 * FRAC_PI_2);
    cr.arc(x + r, y + r, r, 2.0 * FRAC_PI_2, 3.0 * FRAC_PI_2);
    cr.close_path();
}
