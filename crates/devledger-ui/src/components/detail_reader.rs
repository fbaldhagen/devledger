//! The reader page shared by next actions and board tasks: a bar with Back,
//! the item's own buttons, Edit and Delete; then the title, a line of times,
//! the links as buttons, and the details as safe Markdown (ADR 0031, 0032).
//!
//! The component only draws. What the buttons do, and what the text says,
//! stays with the view that owns it.

use std::rc::Rc;

use gtk4 as gtk;
use gtk4::prelude::*;

use crate::board::CardLink;
use crate::context::UiContext;
use crate::markdown_view::MarkdownView;

/// The words a reader's buttons carry (tooltips and screen-reader labels).
#[derive(Debug, Clone, Copy)]
pub struct ReaderLabels {
    /// Shown next to the back arrow ("All actions").
    pub back: &'static str,
    pub back_tooltip: &'static str,
    pub back_accessible: &'static str,
    pub edit_tooltip: &'static str,
    pub delete_tooltip: &'static str,
    pub delete_accessible: &'static str,
}

pub struct DetailReader {
    pub page: gtk::Box,
    pub back: gtk::Button,
    pub edit: gtk::Button,
    pub delete: gtk::Button,
    bar: gtk::Box,
    content: gtk::Box,
    title: gtk::Label,
    meta: gtk::Label,
    links: gtk::Box,
    body: MarkdownView,
    body_frame: gtk::Box,
    hint: gtk::Label,
}

impl DetailReader {
    #[must_use]
    pub fn new(ctx: &UiContext, labels: &ReaderLabels) -> Self {
        // A button with an icon and a label needs its own content box: setting
        // both on the button shows only the icon.
        let back_content = gtk::Box::builder().spacing(6).build();
        back_content.append(&gtk::Image::from_icon_name("go-previous-symbolic"));
        back_content.append(&gtk::Label::new(Some(labels.back)));
        let back = gtk::Button::builder()
            .child(&back_content)
            .tooltip_text(labels.back_tooltip)
            .css_classes(["flat"])
            .build();
        back.update_property(&[gtk::accessible::Property::Label(labels.back_accessible)]);
        let edit = gtk::Button::builder()
            .label("Edit…")
            .tooltip_text(labels.edit_tooltip)
            .build();
        let delete = gtk::Button::builder()
            .icon_name("user-trash-symbolic")
            .tooltip_text(labels.delete_tooltip)
            .build();
        delete.update_property(&[gtk::accessible::Property::Label(labels.delete_accessible)]);

        let bar = gtk::Box::builder()
            .spacing(8)
            .css_classes(["dl-card-header"])
            .build();
        bar.append(&back);
        bar.append(&gtk::Box::builder().hexpand(true).build());
        bar.append(&edit);
        bar.append(&delete);

        // Not selectable: a selectable label takes the initial focus.
        let title = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .selectable(false)
            .css_classes(["dl-detail-title"])
            .build();
        let meta = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .selectable(false)
            .css_classes(["dl-meta"])
            .build();
        // One link per line, each left-aligned. (A wrapping FlowBox
        // mis-measured a short row of buttons, P54.)
        let links = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .halign(gtk::Align::Start)
            .build();

        let banner = ctx.banner().clone();
        let body = MarkdownView::new(Rc::new(move |url| {
            banner.show_error(&format!(
                "Couldn’t open a web browser. The address is {url}."
            ));
        }));
        let body_frame = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["dl-paper"])
            .build();
        body_frame.append(body.widget());
        let hint = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dl-meta", "dl-card-note"])
            .build();

        let page = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        page.append(&bar);
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_start(8)
            .margin_end(8)
            .margin_bottom(8)
            .build();
        content.append(&title);
        content.append(&meta);
        content.append(&links);
        content.append(&body_frame);
        content.append(&hint);
        page.append(&content);
        Self {
            page,
            back,
            edit,
            delete,
            bar,
            content,
            title,
            meta,
            links,
            body,
            body_frame,
            hint,
        }
    }

    /// Puts one of the item's own buttons in the bar, just before Edit.
    pub fn add_action(&self, widget: &impl IsA<gtk::Widget>) {
        let before = self.edit.prev_sibling();
        self.bar.insert_child_after(widget, before.as_ref());
    }

    /// Adds a block under the details (the task's next actions, say).
    pub fn append_content(&self, widget: &impl IsA<gtk::Widget>) {
        self.content.append(widget);
    }

    pub fn set_title(&self, text: &str, dimmed: bool) {
        self.title.set_text(text);
        if dimmed {
            self.title.add_css_class("dim-label");
        } else {
            self.title.remove_css_class("dim-label");
        }
    }

    pub fn set_meta(&self, text: &str) {
        self.meta.set_text(text);
    }

    /// One flat button per link; each follows the same jump as a search result.
    pub fn set_links(&self, ctx: &UiContext, links: &[CardLink]) {
        while let Some(child) = self.links.first_child() {
            self.links.remove(&child);
        }
        for link in links {
            let button = gtk::Button::builder()
                .label(&link.label)
                .tooltip_text("Open")
                .halign(gtk::Align::Start)
                .css_classes(["flat"])
                .build();
            let (ctx, target) = (ctx.clone(), link.target);
            button.connect_clicked(move |_| ctx.navigate(target));
            self.links.append(&button);
        }
        self.links.set_visible(!links.is_empty());
    }

    /// Shows `text` as safe Markdown, or `hint` (a quiet plain line) when
    /// there is nothing to render.
    pub fn set_body(&self, text: &str, is_markdown: bool) {
        if is_markdown {
            self.body.set_markdown(text);
        }
        self.body_frame.set_visible(is_markdown);
        if !is_markdown {
            self.hint.set_text(text);
        }
        self.hint.set_visible(!is_markdown);
    }
}
