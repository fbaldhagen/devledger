//! The Git Explorer's landing page: every checkout as a row, pinned first,
//! with what Git says about it. A click opens its graph (ADR 0035).
//!
//! The rows are the Overview's attention rows (same widget, same colours), so
//! a checkout looks the same wherever it is listed; the rules for what each
//! row says are in `crate::landing`.

use std::cell::RefCell;

use gtk4 as gtk;
use gtk4::prelude::*;

use super::overview::{OpenCheckout, attention_row_widget, note, rule, section};
use crate::landing::{caption, landing_rows};
use crate::overview::AttentionRow;

pub struct LandingPage {
    root: gtk::ScrolledWindow,
    holder: gtk::Box,
    open: RefCell<Option<OpenCheckout>>,
}

impl LandingPage {
    #[must_use]
    pub fn new() -> Self {
        let holder = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(16)
            .margin_bottom(16)
            .margin_start(18)
            .margin_end(18)
            .build();
        let root = gtk::ScrolledWindow::builder()
            .child(&holder)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .hexpand(true)
            .vexpand(true)
            .css_classes(["dl-canvas"])
            .build();
        Self {
            root,
            holder,
            open: RefCell::new(None),
        }
    }

    #[must_use]
    pub fn widget(&self) -> &gtk::ScrolledWindow {
        &self.root
    }

    /// What a click on a row does.
    pub fn connect_open(&self, open: OpenCheckout) {
        *self.open.borrow_mut() = Some(open);
    }

    /// Draws `rows` (already in order), replacing what was shown.
    pub fn show(&self, rows: &[AttentionRow]) {
        while let Some(child) = self.holder.first_child() {
            self.holder.remove(&child);
        }
        let card = section("Choose a repository", &format!("Live · {}", caption(rows)));
        let open = self.open.borrow().clone();
        for (index, row) in rows.iter().enumerate() {
            if index > 0 {
                card.append(&rule());
            }
            card.append(&attention_row_widget(row, open.clone()));
        }
        if rows.is_empty() {
            card.append(&note(
                "Register a repository in the Repositories section (Add Folder or Scan), then open it here.",
            ));
        }
        self.holder.append(card.widget());
    }

    /// The rows for `stored` and the readings so far; a convenience for callers
    /// that hold both.
    pub fn show_readings(
        &self,
        stored: &devledger_application::overview::StoredOverview,
        statuses: &[devledger_application::status::CheckoutStatus],
    ) {
        self.show(&landing_rows(stored, statuses));
    }
}
