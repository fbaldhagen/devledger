//! Draws a parsed Markdown [`Document`] in a read-only text view.
//!
//! All decisions about what is safe live in [`crate::markdown`]; this only
//! draws what that module produced. Links open only on an explicit click
//! (never while the person is selecting text), and the destination is shown
//! in a tooltip first. Nothing is ever fetched.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio, pango};
use gtk4 as gtk;

use crate::markdown::{self, BlockKind, Document, Span};
use crate::theme;

/// Called with the destination when a link could not be opened.
type OpenFailed = Rc<dyn Fn(&str)>;

/// A read-only view of Markdown. Cheap to clone; clones share the widget.
#[derive(Clone)]
pub struct MarkdownView {
    view: gtk::TextView,
    links: Rc<RefCell<Vec<String>>>,
    /// What is shown, kept so it can be redrawn when the theme changes.
    source: Rc<RefCell<String>>,
}

impl std::fmt::Debug for MarkdownView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MarkdownView").finish_non_exhaustive()
    }
}

/// Where in the text the link under the pointer leads, if the pointer is
/// really over link text (not merely on the same line).
fn link_at(view: &gtk::TextView, links: &[String], x: f64, y: f64) -> Option<String> {
    // Truncation to whole pixels is what the text view expects.
    #[allow(clippy::cast_possible_truncation)]
    let (bx, by) = view.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
    let iter = view.iter_at_location(bx, by)?;
    let rect = view.iter_location(&iter);
    let over_glyph = bx >= rect.x()
        && bx < rect.x() + rect.width().max(1)
        && by >= rect.y()
        && by < rect.y() + rect.height();
    if !over_glyph {
        return None;
    }
    iter.tags().iter().find_map(|tag| {
        let name = tag.name()?;
        let index = name.strip_prefix("link-")?.parse::<usize>().ok()?;
        links.get(index).cloned()
    })
}

impl MarkdownView {
    #[must_use]
    pub fn new(on_open_failed: OpenFailed) -> Self {
        let view = gtk::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .wrap_mode(gtk::WrapMode::WordChar)
            .left_margin(6)
            .right_margin(6)
            .top_margin(6)
            .bottom_margin(6)
            .build();
        let links: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));

        let click = gtk::GestureClick::builder().button(1).build();
        click.connect_released({
            let (view, links) = (view.clone(), Rc::clone(&links));
            move |_, _, x, y| {
                // Dragging to select text must not open a link.
                if view.buffer().has_selection() {
                    return;
                }
                let Some(url) = link_at(&view, &links.borrow(), x, y) else {
                    return;
                };
                let failed = Rc::clone(&on_open_failed);
                let window = view.root().and_downcast::<gtk::Window>();
                let target = url.clone();
                gtk::UriLauncher::new(&url).launch(
                    window.as_ref(),
                    gio::Cancellable::NONE,
                    move |result| {
                        if result.is_err() {
                            failed(&target);
                        }
                    },
                );
            }
        });
        view.add_controller(click);

        view.set_has_tooltip(true);
        view.connect_query_tooltip({
            let links = Rc::clone(&links);
            move |view, x, y, keyboard_mode, tooltip| {
                if keyboard_mode {
                    return false;
                }
                match link_at(view, &links.borrow(), f64::from(x), f64::from(y)) {
                    Some(url) => {
                        tooltip.set_text(Some(&format!("Open {url}")));
                        true
                    }
                    None => false,
                }
            }
        });

        let this = Self {
            view,
            links,
            source: Rc::new(RefCell::new(String::new())),
        };
        this.redraw_on_theme_change();
        this
    }

    /// Link colour depends on the theme, so a change of theme (or the view
    /// first getting a style, when it is shown) redraws what is displayed.
    fn redraw_on_theme_change(&self) {
        let redraw = {
            let this = self.clone();
            move || {
                let source = this.source.borrow().clone();
                if !source.is_empty() {
                    this.set_markdown(&source);
                }
            }
        };
        self.view.connect_map({
            let redraw = redraw.clone();
            move |_| redraw()
        });
        if let Some(settings) = gtk::Settings::default() {
            for property in ["gtk-theme-name", "gtk-application-prefer-dark-theme"] {
                let redraw = redraw.clone();
                // The widget restyles after the setting lands, so wait a turn.
                settings.connect_notify_local(Some(property), move |_, _| {
                    let redraw = redraw.clone();
                    gtk::glib::idle_add_local_once(redraw);
                });
            }
        }
    }

    #[must_use]
    pub fn widget(&self) -> &gtk::TextView {
        &self.view
    }

    /// Replaces what is shown with `source`, rendered safely.
    pub fn set_markdown(&self, source: &str) {
        source.clone_into(&mut self.source.borrow_mut());
        let document = markdown::parse(source);
        let buffer = gtk::TextBuffer::new(None);
        let fg = self.view.color();
        let text = theme::Rgb(
            f64::from(fg.red()),
            f64::from(fg.green()),
            f64::from(fg.blue()),
        );
        draw(&buffer, &document, text);
        *self.links.borrow_mut() = document.links;
        self.view.set_buffer(Some(&buffer));
    }
}

fn grey(alpha: f32) -> gdk::RGBA {
    gdk::RGBA::new(0.5, 0.5, 0.5, alpha)
}

/// The text tags every document uses. Created in priority order: later tags
/// win, so inline styles override block styles.
fn create_base_tags(buffer: &gtk::TextBuffer, text: theme::Rgb) {
    buffer.create_tag(Some("para"), &[("pixels-below-lines", &8i32)]);
    for (level, scale) in [
        (1u8, 1.7f64),
        (2, 1.45),
        (3, 1.25),
        (4, 1.1),
        (5, 1.0),
        (6, 1.0),
    ] {
        buffer.create_tag(
            Some(&format!("h{level}")),
            &[
                ("scale", &scale),
                ("weight", &700i32),
                ("pixels-above-lines", &8i32),
                ("pixels-below-lines", &6i32),
            ],
        );
    }
    buffer.create_tag(
        Some("codeblock"),
        &[
            ("family", &"monospace"),
            ("background-rgba", &grey(0.16)),
            ("pixels-below-lines", &8i32),
        ],
    );
    buffer.create_tag(
        Some("rule"),
        &[
            ("foreground-rgba", &grey(0.8)),
            ("pixels-below-lines", &8i32),
        ],
    );
    // Narrowing to GDK's f32 loses nothing visible.
    #[allow(clippy::cast_possible_truncation)]
    let quote = gdk::RGBA::new(
        text.0 as f32,
        text.1 as f32,
        text.2 as f32,
        theme::QUOTE_ALPHA as f32,
    );
    buffer.create_tag(Some("quote"), &[("foreground-rgba", &quote)]);
    buffer.create_tag(Some("bold"), &[("weight", &700i32)]);
    buffer.create_tag(Some("italic"), &[("style", &pango::Style::Italic)]);
    buffer.create_tag(Some("strike"), &[("strikethrough", &true)]);
    buffer.create_tag(
        Some("code"),
        &[("family", &"monospace"), ("background-rgba", &grey(0.18))],
    );
}

/// Margin tag for a block at `indent` levels, in a quote, or hanging for a
/// list item (so a wrapped line sits under the text, not under the marker).
fn margin_tag(
    buffer: &gtk::TextBuffer,
    made: &mut HashSet<String>,
    indent: u8,
    quoted: bool,
    item: bool,
) -> String {
    let name = format!("margin-{indent}-{}-{}", u8::from(quoted), u8::from(item));
    if made.insert(name.clone()) {
        let hang = if item { 18i32 } else { 0 };
        let left = 12 * i32::from(quoted) + 24 * i32::from(indent) + hang;
        buffer.create_tag(Some(&name), &[("left-margin", &left), ("indent", &-hang)]);
    }
    name
}

fn draw(buffer: &gtk::TextBuffer, document: &Document, text: theme::Rgb) {
    let link = theme::link_color(text);
    // Channels are 0..=1, so narrowing to GDK's f32 loses nothing visible.
    #[allow(clippy::cast_possible_truncation)]
    let link_rgba = gdk::RGBA::new(link.0 as f32, link.1 as f32, link.2 as f32, 1.0);
    create_base_tags(buffer, text);
    for index in 0..document.links.len() {
        buffer.create_tag(
            Some(&format!("link-{index}")),
            &[
                ("foreground-rgba", &link_rgba),
                ("underline", &pango::Underline::Single),
            ],
        );
    }

    let mut made = HashSet::new();
    for block in &document.blocks {
        let start = buffer.end_iter().offset();
        match &block.kind {
            BlockKind::Rule => insert(buffer, "────────────────────────"),
            BlockKind::Code => {
                for span in &block.spans {
                    insert(buffer, &span.text);
                }
            }
            kind => {
                if let BlockKind::Item { marker } = kind {
                    insert(buffer, &format!("{marker} "));
                }
                for span in &block.spans {
                    draw_span(buffer, span);
                }
            }
        }
        insert(buffer, "\n");
        let end = buffer.end_iter().offset();

        let item = matches!(block.kind, BlockKind::Item { .. });
        let margin = margin_tag(buffer, &mut made, block.indent, block.quoted, item);
        let kind_tag = match &block.kind {
            BlockKind::Paragraph | BlockKind::Item { .. } => "para".to_owned(),
            BlockKind::Heading(level) => format!("h{level}"),
            BlockKind::Code => "codeblock".to_owned(),
            BlockKind::Rule => "rule".to_owned(),
        };
        apply(buffer, &kind_tag, start, end);
        apply(buffer, &margin, start, end);
        if block.quoted {
            apply(buffer, "quote", start, end);
        }
    }

    if document.truncated {
        let start = buffer.end_iter().offset();
        insert(buffer, "The rest of this entry is too long to show here.\n");
        let end = buffer.end_iter().offset();
        apply(buffer, "italic", start, end);
    }
}

fn draw_span(buffer: &gtk::TextBuffer, span: &Span) {
    let start = buffer.end_iter().offset();
    insert(buffer, &span.text);
    let end = buffer.end_iter().offset();
    for (on, name) in [
        (span.bold, "bold"),
        (span.italic, "italic"),
        (span.strike, "strike"),
        (span.code, "code"),
    ] {
        if on {
            apply(buffer, name, start, end);
        }
    }
    if let Some(index) = span.link {
        apply(buffer, &format!("link-{index}"), start, end);
    }
}

fn insert(buffer: &gtk::TextBuffer, text: &str) {
    let mut end = buffer.end_iter();
    buffer.insert(&mut end, text);
}

fn apply(buffer: &gtk::TextBuffer, name: &str, start: i32, end: i32) {
    if start < end {
        buffer.apply_tag_by_name(
            name,
            &buffer.iter_at_offset(start),
            &buffer.iter_at_offset(end),
        );
    }
}
