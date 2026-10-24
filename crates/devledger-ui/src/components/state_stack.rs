use std::fmt;
use std::rc::Rc;

use gtk4 as gtk;
use gtk4::prelude::*;

use super::status_page;

const LOADING: &str = "loading";
const EMPTY: &str = "empty";
const ERROR: &str = "error";
const CONTENT: &str = "content";

/// Switches a region between loading, empty, error and content states.
///
/// Every data-backed region uses this so that no view can forget one of the
/// states the specification requires.
#[derive(Clone)]
pub struct StateStack {
    stack: gtk::Stack,
    retry: Rc<dyn Fn()>,
}

impl fmt::Debug for StateStack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StateStack").finish_non_exhaustive()
    }
}

impl StateStack {
    /// Wraps `content`. `on_retry` is invoked by the button on the error page.
    /// The initial state is "loading".
    pub fn new(content: &impl IsA<gtk::Widget>, on_retry: impl Fn() + 'static) -> Self {
        let stack = gtk::Stack::builder().hexpand(true).vexpand(true).build();
        stack.add_named(content, Some(CONTENT));
        stack.add_named(&loading_page(), Some(LOADING));
        stack.set_visible_child_name(LOADING);
        Self {
            stack,
            retry: Rc::new(on_retry),
        }
    }

    #[must_use]
    pub fn widget(&self) -> &gtk::Stack {
        &self.stack
    }

    pub fn show_loading(&self) {
        self.stack.set_visible_child_name(LOADING);
    }

    pub fn show_content(&self) {
        self.stack.set_visible_child_name(CONTENT);
    }

    pub fn show_empty(&self, icon_name: &str, title: &str, description: &str) {
        self.set_page(EMPTY, &status_page(icon_name, title, description, None));
    }

    pub fn show_error(&self, message: &str) {
        let retry = Rc::clone(&self.retry);
        let page = status_page(
            "dialog-error-symbolic",
            "Something went wrong",
            message,
            Some(("Try Again", retry)),
        );
        self.set_page(ERROR, &page);
    }

    fn set_page(&self, name: &str, page: &impl IsA<gtk::Widget>) {
        if let Some(old) = self.stack.child_by_name(name) {
            self.stack.remove(&old);
        }
        self.stack.add_named(page, Some(name));
        self.stack.set_visible_child_name(name);
    }
}

fn loading_page() -> gtk::Box {
    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    page.append(
        &gtk::Spinner::builder()
            .spinning(true)
            .width_request(32)
            .height_request(32)
            .build(),
    );
    page.append(
        &gtk::Label::builder()
            .label("Loading…")
            .css_classes(["dim-label"])
            .build(),
    );
    page
}
