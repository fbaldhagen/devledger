//! The Overview: what needs attention across every project and checkout.
//!
//! Stored data (notes, decisions, next actions) appears at once. Local
//! repositories are then *read live*, one Git process per checkout, and the
//! page fills in as each step finishes. Nothing is read in the background:
//! the page is current when it is shown or refreshed (F5), and says so.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use devledger_application::ApplicationResult;
use devledger_application::overview::{RecentCommits, Severity, StoredOverview};
use devledger_application::ports::SearchTarget;
use devledger_application::status::CheckoutStatus;
use devledger_domain::common::Timestamp;
use devledger_domain::repositories::LocalCheckoutId;
use gtk4 as gtk;
use gtk4::prelude::*;

use crate::bridge::TaskHandle;
use crate::components::{StateStack, first_available};
use crate::context::UiContext;
use crate::errors::user_message;
use crate::format;
use crate::navigation::Section;
use crate::overview::{
    self, AttentionRow, GithubLine, ItemRow, Shown, UPSTREAM_NOTE, actions_more, follow_ups_more,
};

pub(super) type Navigate = Rc<dyn Fn(SearchTarget)>;
pub(super) type OpenCheckout = Rc<dyn Fn(LocalCheckoutId)>;

/// What a reload produced from DevLedger's own storage.
struct Loaded {
    stored: StoredOverview,
    signed_in: bool,
}

pub(super) enum Live {
    Reading,
    Done(Vec<CheckoutStatus>),
}

pub(super) enum Commits {
    Waiting,
    Done(RecentCommits),
}

struct Data {
    loaded: Loaded,
    live: Live,
    commits: Commits,
}

/// The "Overview" section.
pub struct OverviewView {
    inner: Rc<Inner>,
}

struct Inner {
    ctx: UiContext,
    state: StateStack,
    sections: gtk::Box,
    data: RefCell<Option<Data>>,
    generation: Cell<u64>,
    running: RefCell<Option<TaskHandle>>,
    navigate: RefCell<Option<Navigate>>,
    open_checkout: RefCell<Option<OpenCheckout>>,
}

impl OverviewView {
    pub fn new(ctx: &UiContext) -> Self {
        let inner = Rc::new_cyclic(|me: &Weak<Inner>| {
            let sections = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(22)
                .margin_top(18)
                .margin_bottom(24)
                .margin_start(24)
                .margin_end(24)
                .build();
            let scroller = gtk::ScrolledWindow::builder()
                .child(&sections)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .hexpand(true)
                .vexpand(true)
                .build();
            let retry = me.clone();
            let state = StateStack::new(&scroller, move || {
                if let Some(inner) = retry.upgrade() {
                    inner.reload();
                }
            });
            Inner {
                ctx: ctx.clone(),
                state,
                sections,
                data: RefCell::new(None),
                generation: Cell::new(0),
                running: RefCell::new(None),
                navigate: RefCell::new(None),
                open_checkout: RefCell::new(None),
            }
        });
        Self { inner }
    }

    pub fn widget(&self) -> &gtk::Stack {
        self.inner.state.widget()
    }

    /// Lets rows open the thing they are about.
    pub fn connect(&self, navigate: Navigate, open_checkout: OpenCheckout) {
        *self.inner.navigate.borrow_mut() = Some(navigate);
        *self.inner.open_checkout.borrow_mut() = Some(open_checkout);
    }

    /// Reads everything again: stored data, then live checkouts.
    pub fn reload(&self) {
        self.inner.reload();
    }
}

impl Inner {
    fn reload(self: &Rc<Self>) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        // An older live reading is obsolete: stop its Git processes.
        if let Some(task) = self.running.borrow_mut().take() {
            task.abort();
        }
        if self.data.borrow().is_none() {
            self.state.show_loading();
        }

        let this = Rc::clone(self);
        self.ctx.call(
            |services| -> ApplicationResult<Loaded> {
                let stored = services.overview.stored()?;
                // A locked keyring must not hide the overview.
                let signed_in = services.github.status().is_ok_and(|status| {
                    matches!(
                        status.state,
                        devledger_application::github::AccountState::SignedIn { .. }
                    )
                });
                Ok(Loaded { stored, signed_in })
            },
            move |result| {
                if this.generation.get() != generation {
                    return;
                }
                match result {
                    Ok(loaded) => this.stored_arrived(loaded, generation),
                    Err(error) => this.state.show_error(&user_message(&error)),
                }
            },
        );
    }

    fn stored_arrived(self: &Rc<Self>, loaded: Loaded, generation: u64) {
        let checkouts = loaded.stored.checkouts.clone();
        let blank = overview::is_blank(&loaded.stored);
        *self.data.borrow_mut() = Some(Data {
            loaded,
            live: if checkouts.is_empty() {
                Live::Done(Vec::new())
            } else {
                Live::Reading
            },
            commits: Commits::Waiting,
        });
        if blank {
            self.state.show_empty(
                first_available(Section::Overview.icon_candidates()),
                "Nothing here yet",
                "Add a repository or create a project and the Overview will show what needs \
                 your attention.",
            );
            return;
        }
        self.render();
        self.state.show_content();
        if !checkouts.is_empty() {
            self.read_live(checkouts, generation);
        }
    }

    /// One Git reading per checkout, then recent commits from the readable ones.
    fn read_live(
        self: &Rc<Self>,
        checkouts: Vec<devledger_domain::repositories::LocalCheckout>,
        generation: u64,
    ) {
        let this = Rc::clone(self);
        let stored = self
            .data
            .borrow()
            .as_ref()
            .map(|data| data.loaded.stored.clone());
        let Some(stored) = stored else { return };
        let handle = self.ctx.run(
            move |services| async move {
                let statuses = services.status.observe(&checkouts).await;
                let commits = services.overview.recent_commits(&stored, &statuses).await;
                (statuses, commits)
            },
            move |(statuses, commits)| {
                if this.generation.get() != generation {
                    return;
                }
                if let Some(data) = this.data.borrow_mut().as_mut() {
                    data.live = Live::Done(statuses);
                    data.commits = Commits::Done(commits);
                }
                this.render();
            },
        );
        *self.running.borrow_mut() = Some(handle);
    }

    // ---------- drawing ----------

    fn render(&self) {
        clear(&self.sections);
        let data = self.data.borrow();
        let Some(data) = data.as_ref() else { return };
        let (stored, now) = (&data.loaded.stored, stored_now(&data.loaded.stored));
        let time = format::timestamp;

        self.sections.append(&Self::header());
        self.sections.append(&self.local_section(data, &time));
        let actions = overview::action_rows(stored, &time);
        self.sections.append(&self.items_section(
            "Next actions",
            "Stored here",
            &actions,
            actions_more,
        ));
        let follow_ups = overview::follow_up_rows(stored, &time);
        self.sections.append(&self.items_section(
            "Journal follow-ups",
            "Stored here",
            &follow_ups,
            follow_ups_more,
        ));
        self.sections.append(&self.items_section(
            "Recent notes",
            "Stored here",
            &plain(overview::recent_note_rows(stored, &time)),
            |_| None,
        ));
        self.sections.append(&self.items_section(
            "Recent decisions",
            "Stored here",
            &plain(overview::recent_decision_rows(stored, &time)),
            |_| None,
        ));
        self.sections.append(&self.commits_section(data, &time));
        self.sections.append(&github_section(&overview::github_line(
            &stored.sync,
            data.loaded.signed_in,
            &time,
            now,
        )));
    }

    fn header() -> gtk::Box {
        let row = gtk::Box::builder().spacing(12).build();
        row.append(
            &gtk::Label::builder()
                .label("Overview")
                .xalign(0.0)
                .hexpand(true)
                .css_classes(["title-1"])
                .build(),
        );
        row.append(
            &gtk::Button::builder()
                .label("Refresh")
                .action_name("win.refresh")
                .tooltip_text("Read everything again (F5)")
                .valign(gtk::Align::Center)
                .build(),
        );
        row
    }

    fn local_section(&self, data: &Data, time: &dyn Fn(Timestamp) -> String) -> gtk::Box {
        let stored = &data.loaded.stored;
        let (caption, body) = match &data.live {
            Live::Reading => (
                "Live · reading repositories…".to_owned(),
                vec![dim(
                    "Looking at each local repository. Notes and actions below are already current.",
                )],
            ),
            Live::Done(statuses) => {
                let rows = overview::attention_rows(stored, statuses);
                let mut body = vec![dim(&overview::attention_summary(
                    stored.checkouts.len(),
                    &rows,
                ))];
                if !rows.is_empty() {
                    body.push(dim(UPSTREAM_NOTE));
                }
                body.extend(rows.iter().map(|row| self.attention_row(row)));
                (overview::live_label(statuses, time), body)
            }
        };
        let section = section("Local repositories", &caption, false);
        for widget in body {
            section.append(&widget);
        }
        section
    }

    fn attention_row(&self, row: &AttentionRow) -> gtk::Widget {
        attention_row_widget(row, self.open_checkout.borrow().clone())
    }

    fn items_section<Id: 'static>(
        &self,
        title: &str,
        caption: &str,
        shown: &Shown<ItemRow<Id>>,
        more: fn(Option<usize>) -> Option<String>,
    ) -> gtk::Box {
        items_section(
            title,
            caption,
            shown,
            more,
            empty_text(title),
            self.navigate.borrow().as_ref(),
            "title-3",
        )
    }

    fn commits_section(&self, data: &Data, time: &dyn Fn(Timestamp) -> String) -> gtk::Box {
        let section = section("Recent commits", "Live · read from local checkouts", false);
        let Commits::Done(result) = &data.commits else {
            section.append(&dim("Waiting for the repositories to be read…"));
            return section;
        };
        let rows = overview::commit_rows(&data.loaded.stored, &result.commits, time);
        if rows.is_empty() {
            section.append(&dim("No commits found in the local repositories."));
        }
        let open = self.open_checkout.borrow().clone();
        for row in rows {
            let content = item_content(&row.subject, &row.detail);
            let id = row.checkout;
            let action = open
                .clone()
                .map(|open| Rc::new(move || open(id)) as Rc<dyn Fn()>);
            section.append(&clickable(&content, action));
        }
        if let Some(note) = overview::commits_note(result) {
            section.append(&dim(&note));
        }
        section
    }
}

/// One checkout that needs attention; clicking it opens it in the Git Explorer.
pub(super) fn attention_row_widget(row: &AttentionRow, open: Option<OpenCheckout>) -> gtk::Widget {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(3)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(8)
        .margin_end(8)
        .build();
    content.append(&left(&row.title, &["heading"]));
    let badges = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .column_spacing(12)
        .max_children_per_line(8)
        .homogeneous(false)
        .build();
    for badge in &row.badges {
        badges.append(&left(&badge.text, &[severity_class(badge.severity)]));
    }
    content.append(&badges);
    if !row.context.is_empty() {
        content.append(&left(&row.context, &["dim-label", "caption"]));
    }
    if let Some(problem) = &row.problem {
        content.append(&left(problem, &["dim-label", "caption"]));
    }
    let id = row.checkout;
    clickable(
        &content,
        open.map(|open| Rc::new(move || open(id)) as Rc<dyn Fn()>),
    )
}

/// A titled list of rows that each open what they are about.
pub(super) fn items_section<Id: 'static>(
    title: &str,
    caption: &str,
    shown: &Shown<ItemRow<Id>>,
    more: fn(Option<usize>) -> Option<String>,
    empty: &str,
    navigate: Option<&Navigate>,
    title_class: &str,
) -> gtk::Box {
    let section = titled_section(title, caption, false, title_class);
    if shown.rows.is_empty() {
        section.append(&dim(empty));
        return section;
    }
    for row in &shown.rows {
        let content = item_content(&row.title, &row.detail);
        let target = row.target;
        let action = navigate
            .cloned()
            .zip(target)
            .map(|(go, target)| Rc::new(move || go(target)) as Rc<dyn Fn()>);
        section.append(&clickable(&content, action));
    }
    if let Some(text) = more(shown.hidden) {
        section.append(&dim(&text));
    }
    section
}

fn stored_now(stored: &StoredOverview) -> Timestamp {
    stored.generated_at
}

pub(super) fn plain<Id>(rows: Vec<ItemRow<Id>>) -> Shown<ItemRow<Id>> {
    Shown { rows, hidden: None }
}

fn empty_text(section: &str) -> &'static str {
    match section {
        "Next actions" => "No open next actions.",
        "Journal follow-ups" => "No journal entries are waiting for a follow-up.",
        "Recent notes" => "No journal entries yet.",
        _ => "No decisions recorded yet.",
    }
}

fn github_section(line: &GithubLine) -> gtk::Box {
    let section = section("GitHub", "Cached · not a live reading", line.warn);
    section.append(&dim(&line.text));
    section
}

pub(super) fn severity_class(severity: Severity) -> &'static str {
    match severity {
        Severity::Problem => "error",
        Severity::Attention => "warning",
        Severity::Notice => "dim-label",
    }
}

// ---------- small widgets ----------

/// A heading with a line saying what kind of information follows.
pub(super) fn section(title: &str, caption: &str, warn: bool) -> gtk::Box {
    titled_section(title, caption, warn, "title-3")
}

/// [`section`] with the heading's style chosen, for the smaller project pane.
pub(super) fn titled_section(
    title: &str,
    caption: &str,
    warn: bool,
    title_class: &str,
) -> gtk::Box {
    let section = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();
    section.append(&left(title, &[title_class]));
    let classes: &[&str] = if warn {
        &["caption", "warning"]
    } else {
        &["caption", "dim-label"]
    };
    section.append(&left(caption, classes));
    section
}

pub(super) fn left(text: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .css_classes(classes.to_vec())
        .build()
}

pub(super) fn dim(text: &str) -> gtk::Widget {
    left(text, &["dim-label"]).upcast()
}

pub(super) fn item_content(title: &str, detail: &str) -> gtk::Box {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .margin_top(4)
        .margin_bottom(4)
        .margin_start(8)
        .margin_end(8)
        .build();
    content.append(&left(title, &[]));
    content.append(&left(detail, &["dim-label", "caption"]));
    content
}

/// A flat button around `content`, or the content alone when there is
/// nowhere to go.
pub(super) fn clickable(content: &gtk::Box, action: Option<Rc<dyn Fn()>>) -> gtk::Widget {
    let Some(action) = action else {
        return content.clone().upcast();
    };
    let button = gtk::Button::builder()
        .child(content)
        .css_classes(["flat"])
        .build();
    button.connect_clicked(move |_| action());
    button.upcast()
}

pub(super) fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}
