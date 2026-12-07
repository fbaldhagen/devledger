//! Lets a detail pane be narrower than its content wants.

use gtk::prelude::*;
use gtk4 as gtk;

/// Wraps `child` so that, when the space is narrower than the child's own
/// minimum width, the child scrolls sideways instead of forcing the window
/// wider or being cut off. Vertical scrolling stays with the child.
#[must_use]
pub fn fit_width(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .hexpand(true)
        .vexpand(true)
        .child(child)
        .build()
}
