//! The Overview: what needs attention across every project and checkout.
//!
//! Stored data (notes, decisions, next actions) appears at once. Local
//! repositories are then *read live*, one Git process per checkout, and the
//! page fills in as each step finishes. Nothing is read in the background:
//! the page is current when it is shown or refreshed (F5), and says so.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use devledger_application::ApplicationResult;
use devledger_application::overview::{
    RecentCommitSettings, RecentCommits, Severity, StoredOverview,
};
use devledger_application::ports::{RemoteSyncState, SearchTarget};
use devledger_application::status::CheckoutStatus;
use devledger_domain::common::Timestamp;
use devledger_domain::repositories::LocalCheckoutId;
use gtk4 as gtk;
use gtk4::prelude::*;

use super::commit_menu::{self, MenuInput};
use crate::bridge::TaskHandle;
use crate::commit_menu as menu_rules;
use crate::components::{Card, Source, StateStack, chip, first_available};
use crate::context::UiContext;
use crate::errors::user_message;
use crate::format;
use crate::inventory::refresh_summary;
use crate::navigation::Section;
use crate::overview::{
    self, AttentionRow, GithubLine, GithubTone, ItemRow, Shown, UPSTREAM_NOTE, actions_more,
    follow_ups_more,
};
use crate::remote::{RefreshOutcome, RefreshState, RemoteRefreshController};

pub(super) type Navigate = Rc<dyn Fn(SearchTarget)>;
pub(super) type OpenCheckout = Rc<dyn Fn(LocalCheckoutId)>;

/// What a reload produced from DevLedger's own storage.
struct Loaded {
    stored: StoredOverview,
    signed_in: bool,
    /// The automatic refresh interval in minutes; `0` is off. It sets how old
    /// the GitHub data may be before the card stops calling it fresh.
    interval_minutes: u32,
    /// How many recent commits to list and from where.
    commit_settings: RecentCommitSettings,
}

/// What the GitHub card reads besides the stored overview.
struct GithubReading {
    sync: RemoteSyncState,
    signed_in: bool,
    interval_minutes: u32,
}

fn read_github(services: &devledger_application::AppServices) -> ApplicationResult<GithubReading> {
    // A locked keyring or unreadable preferences must not hide the overview.
    let signed_in = services.github.status().is_ok_and(|status| {
        matches!(
            status.state,
            devledger_application::github::AccountState::SignedIn { .. }
        )
    });
    let interval_minutes = services
        .preferences
        .load()
        .map_or(0, |preferences| preferences.github_refresh_minutes);
    Ok(GithubReading {
        sync: services.remote.state()?,
        signed_in,
        interval_minutes,
    })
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
    refresh: RemoteRefreshController,
    /// What the last refresh the person started said, until the next one.
    refresh_note: RefCell<Option<String>>,
    /// The "Show…" button. One button for the life of the view, so an open
    /// menu is not destroyed when the page is drawn again.
    commit_menu: gtk::MenuButton,
    /// Set when the commit choice could not be saved.
    commit_note: RefCell<Option<String>>,
    state: StateStack,
    sections: gtk::Box,
    data: RefCell<Option<Data>>,
    generation: Cell<u64>,
    running: RefCell<Option<TaskHandle>>,
    navigate: RefCell<Option<Navigate>>,
    open_checkout: RefCell<Option<OpenCheckout>>,
}

impl OverviewView {
    pub fn new(ctx: &UiContext, refresh: &RemoteRefreshController) -> Self {
        let inner = Rc::new_cyclic(|me: &Weak<Inner>| {
            let sections = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(16)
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
            let menu = commit_menu::button(
                {
                    let me = me.clone();
                    Rc::new(move || me.upgrade().and_then(|inner| inner.menu_input()))
                },
                {
                    let me = me.clone();
                    Rc::new(move |settings| {
                        if let Some(inner) = me.upgrade() {
                            inner.commit_settings_chosen(settings);
                        }
                    })
                },
            );
            Inner {
                ctx: ctx.clone(),
                refresh: refresh.clone(),
                refresh_note: RefCell::new(None),
                commit_menu: menu,
                commit_note: RefCell::new(None),
                state,
                sections,
                data: RefCell::new(None),
                generation: Cell::new(0),
                running: RefCell::new(None),
                navigate: RefCell::new(None),
                open_checkout: RefCell::new(None),
            }
        });
        let weak = Rc::downgrade(&inner);
        refresh.subscribe(move |state| {
            if let Some(inner) = weak.upgrade() {
                inner.on_refresh_state(state);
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
                let github = read_github(services)?;
                // Unreadable preferences must not hide the overview either.
                let commit_settings = services
                    .preferences
                    .recent_commit_settings()
                    .unwrap_or_default();
                Ok(Loaded {
                    stored,
                    signed_in: github.signed_in,
                    interval_minutes: github.interval_minutes,
                    commit_settings,
                })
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

    /// The GitHub card follows the shared refresh controller: it shows a
    /// running refresh, and re-reads only the sync state when one ends.
    fn on_refresh_state(self: &Rc<Self>, state: &RefreshState) {
        match state {
            RefreshState::Idle => {}
            RefreshState::Running => {
                self.refresh_note.borrow_mut().take();
                self.render_if_loaded();
            }
            RefreshState::Finished { outcome, automatic } => {
                // Automatic failures are recorded in the sync state, which
                // the card shows; only the person's own request gets a note.
                if !automatic {
                    *self.refresh_note.borrow_mut() = Some(match outcome {
                        RefreshOutcome::Done(report) => refresh_summary(report),
                        RefreshOutcome::Failed(message) => message.clone(),
                    });
                }
                self.reload_github();
            }
        }
    }

    fn render_if_loaded(&self) {
        if self.data.borrow().is_some() {
            self.render();
        }
    }

    /// Re-reads the sync state alone: no Git process is started again.
    fn reload_github(self: &Rc<Self>) {
        let generation = self.generation.get();
        let this = Rc::clone(self);
        self.ctx.call(read_github, move |result| {
            // A full reload that started meanwhile reads this too.
            if this.generation.get() != generation {
                return;
            }
            match result {
                Ok(reading) => {
                    if let Some(data) = this.data.borrow_mut().as_mut() {
                        data.loaded.stored.sync = reading.sync;
                        data.loaded.signed_in = reading.signed_in;
                        data.loaded.interval_minutes = reading.interval_minutes;
                    }
                    this.render_if_loaded();
                }
                Err(error) => tracing::warn!(%error, "could not re-read the GitHub state"),
            }
        });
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
        let read = self.data.borrow().as_ref().map(|data| {
            (
                data.loaded.stored.clone(),
                data.loaded.commit_settings.clone(),
            )
        });
        let Some((stored, settings)) = read else {
            return;
        };
        let used = settings.clone();
        let handle = self.ctx.run(
            move |services| async move {
                let statuses = services.status.observe(&checkouts).await;
                let commits = services
                    .overview
                    .recent_commits(&stored, &statuses, &settings)
                    .await;
                (statuses, commits)
            },
            move |(statuses, commits)| {
                if this.generation.get() != generation {
                    return;
                }
                // The choice may have changed while the checkouts were read.
                let outdated = {
                    let mut data = this.data.borrow_mut();
                    data.as_mut().is_some_and(|data| {
                        data.live = Live::Done(statuses);
                        data.commits = Commits::Done(commits);
                        data.loaded.commit_settings != used
                    })
                };
                this.render();
                if outdated {
                    this.reread_commits();
                }
            },
        );
        *self.running.borrow_mut() = Some(handle);
    }

    /// What the "Show…" menu opens with; `None` until the page has loaded.
    fn menu_input(&self) -> Option<MenuInput> {
        let data = self.data.borrow();
        let data = data.as_ref()?;
        Some(MenuInput {
            settings: data.loaded.commit_settings.clone(),
            choices: menu_rules::source_choices(&data.loaded.stored),
        })
    }

    /// The menu closed with a different choice: use it now, remember it, and
    /// read the commits again. The checkouts are not read again.
    fn commit_settings_chosen(self: &Rc<Self>, settings: RecentCommitSettings) {
        if let Some(data) = self.data.borrow_mut().as_mut() {
            data.loaded.commit_settings = settings.clone();
        }
        self.commit_note.borrow_mut().take();
        let this = Rc::clone(self);
        self.ctx.call(
            move |services| services.preferences.set_recent_commit_settings(&settings),
            move |result| {
                if let Err(error) = result {
                    *this.commit_note.borrow_mut() = Some(format!(
                        "This choice could not be remembered: {}",
                        user_message(&error)
                    ));
                    this.render_if_loaded();
                }
            },
        );
        self.reread_commits();
    }

    /// Reads recent commits again from the checkouts already read. While
    /// those are still being read, the running read notices the new choice
    /// when it ends and calls this then.
    fn reread_commits(self: &Rc<Self>) {
        let generation = self.generation.get();
        let job = {
            let mut data = self.data.borrow_mut();
            let Some(data) = data.as_mut() else { return };
            let Live::Done(statuses) = &data.live else {
                return;
            };
            let job = (
                data.loaded.stored.clone(),
                statuses.clone(),
                data.loaded.commit_settings.clone(),
            );
            data.commits = Commits::Waiting;
            job
        };
        // A reading started by an earlier choice is obsolete.
        if let Some(task) = self.running.borrow_mut().take() {
            task.abort();
        }
        self.render();
        let this = Rc::clone(self);
        let handle = self.ctx.run(
            move |services| async move {
                let (stored, statuses, settings) = job;
                services
                    .overview
                    .recent_commits(&stored, &statuses, &settings)
                    .await
            },
            move |commits| {
                if this.generation.get() != generation {
                    return;
                }
                if let Some(data) = this.data.borrow_mut().as_mut() {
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

        self.sections
            .append(&Self::header(&overview::page_subtitle(stored)));
        let attention = match &data.live {
            Live::Reading => None,
            Live::Done(statuses) => Some(overview::attention_rows(stored, statuses)),
        };
        self.sections.append(&tiles_row(&overview::summary_tiles(
            stored,
            attention.as_deref(),
        )));

        // Two columns: what is happening on this machine on the left, what
        // DevLedger has been told to remember on the right.
        let columns = gtk::Box::builder().spacing(16).homogeneous(true).build();
        let first = column();
        let second = column();
        first.append(self.local_section(data, &time).widget());
        first.append(self.commits_section(data, &time).widget());

        // A short, status-like card: first, so it is never below the fold.
        second.append(self.github_card(data, &time, now).widget());
        let actions = overview::action_rows(stored, &time);
        second.append(
            self.items_section("Next actions", "Stored here", &actions, actions_more)
                .widget(),
        );
        let follow_ups = overview::follow_up_rows(stored, &time);
        second.append(
            self.items_section(
                "Journal follow-ups",
                "Stored here",
                &follow_ups,
                follow_ups_more,
            )
            .widget(),
        );
        second.append(
            self.items_section(
                "Recent notes",
                "Stored here",
                &plain(overview::recent_note_rows(stored, &time)),
                |_| None,
            )
            .widget(),
        );
        second.append(
            self.items_section(
                "Recent decisions",
                "Stored here",
                &plain(overview::recent_decision_rows(stored, &time)),
                |_| None,
            )
            .widget(),
        );
        columns.append(&first);
        columns.append(&second);
        self.sections.append(&columns);
    }

    fn header(subtitle: &str) -> gtk::Box {
        let row = gtk::Box::builder().spacing(12).build();
        let titles = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        titles.append(&left("Overview", &["dl-page-title"]));
        titles.append(&left(subtitle, &["dl-page-subtitle"]));
        row.append(&titles);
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

    fn local_section(&self, data: &Data, time: &dyn Fn(Timestamp) -> String) -> Card {
        let stored = &data.loaded.stored;
        let (caption, body) = match &data.live {
            Live::Reading => (
                "Live · reading repositories…".to_owned(),
                vec![note(
                    "Looking at each local repository. Notes and actions are already current.",
                )],
            ),
            Live::Done(statuses) => {
                let rows = overview::attention_rows(stored, statuses);
                let mut body = vec![note(&overview::attention_summary(
                    stored.checkouts.len(),
                    &rows,
                ))];
                if !rows.is_empty() {
                    body.push(note(UPSTREAM_NOTE));
                }
                let mut first = true;
                for row in &rows {
                    if !first {
                        body.push(rule());
                    }
                    first = false;
                    body.push(self.attention_row(row));
                }
                (overview::live_label(statuses, time), body)
            }
        };
        let card = section("Local repositories", &caption);
        for widget in body {
            card.append(&widget);
        }
        card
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
    ) -> Card {
        items_section(
            title,
            caption,
            shown,
            more,
            empty_text(title),
            self.navigate.borrow().as_ref(),
        )
    }

    /// The GitHub card: tone says how far the cached data can be trusted,
    /// and the button asks for a refresh through the shared controller.
    fn github_card(&self, data: &Data, time: &dyn Fn(Timestamp) -> String, now: Timestamp) -> Card {
        let line = overview::github_line(
            &data.loaded.stored.sync,
            data.loaded.signed_in,
            data.loaded.interval_minutes,
            time,
            now,
        );
        let running = self.refresh.is_running();
        let card = github_card(&line);
        let button = gtk::Button::builder()
            .label(if running { "Refreshing…" } else { "Refresh" })
            .sensitive(!running && data.loaded.signed_in)
            .valign(gtk::Align::Center)
            .tooltip_text(if data.loaded.signed_in {
                "List your GitHub repositories again"
            } else {
                "Sign in to GitHub in Settings first"
            })
            .build();
        let refresh = self.refresh.clone();
        button.connect_clicked(move |_| refresh.start(false));
        card.add_action(&button);
        card.append(&note(&line.text));
        if let Some(text) = self.refresh_note.borrow().as_deref() {
            card.append(&note(text));
        }
        card
    }

    fn commits_section(&self, data: &Data, time: &dyn Fn(Timestamp) -> String) -> Card {
        let choices = menu_rules::source_choices(&data.loaded.stored);
        let settings = &data.loaded.commit_settings;
        let card = section("Recent commits", &menu_rules::caption(settings, &choices));
        // The button outlives the page's cards: take it from the old header.
        if self.commit_menu.parent().is_some() {
            self.commit_menu.unparent();
        }
        card.add_action(&self.commit_menu);
        let Commits::Done(result) = &data.commits else {
            card.append(&note("Waiting for the repositories to be read…"));
            return card;
        };
        let rows = overview::commit_rows(&data.loaded.stored, &result.commits, time, true);
        if rows.is_empty() {
            card.append(&note(menu_rules::empty_text(settings, &choices)));
        }
        let open = self.open_checkout.borrow().clone();
        let mut first = true;
        for row in rows {
            if !first {
                card.append(&rule());
            }
            first = false;
            let content = commit_content(&row);
            let id = row.checkout;
            let action = open
                .clone()
                .map(|open| Rc::new(move || open(id)) as Rc<dyn Fn()>);
            card.append(&clickable(&content, action));
        }
        if let Some(text) = overview::commits_note(result) {
            card.append(&note(&text));
        }
        if let Some(text) = self.commit_note.borrow().as_deref() {
            card.append(&note(text));
        }
        card
    }
}

/// One checkout that needs attention; clicking it opens it in the Git Explorer.
/// Its left edge and its chips are coloured by how urgent each reason is.
pub(super) fn attention_row_widget(row: &AttentionRow, open: Option<OpenCheckout>) -> gtk::Widget {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(5)
        .margin_top(7)
        .margin_bottom(7)
        .margin_start(8)
        .margin_end(8)
        .build();
    content.append(&left(&row.title, &["dl-row-title"]));
    let badges = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .column_spacing(6)
        .row_spacing(4)
        .max_children_per_line(8)
        .homogeneous(false)
        .build();
    for badge in &row.badges {
        badges.append(&chip(&badge.text, severity_class(badge.severity)));
    }
    content.append(&badges);
    if !row.context.is_empty() {
        content.append(&left(&row.context, &["dl-meta"]));
    }
    if let Some(problem) = &row.problem {
        content.append(&left(problem, &["dl-meta"]));
    }
    let id = row.checkout;
    let widget = clickable(
        &content,
        open.map(|open| Rc::new(move || open(id)) as Rc<dyn Fn()>),
    );
    widget.add_css_class("dl-row");
    widget.add_css_class(severity_class(row.severity));
    widget
}

/// A titled list of rows that each open what they are about.
pub(super) fn items_section<Id: 'static>(
    title: &str,
    caption: &str,
    shown: &Shown<ItemRow<Id>>,
    more: fn(Option<usize>) -> Option<String>,
    empty: &str,
    navigate: Option<&Navigate>,
) -> Card {
    let card = section(title, caption);
    if shown.rows.is_empty() {
        card.append(&note(empty));
        return card;
    }
    for (index, row) in shown.rows.iter().enumerate() {
        if index > 0 {
            card.append(&rule());
        }
        let content = item_content(&row.title, &row.detail);
        let target = row.target;
        let action = navigate
            .cloned()
            .zip(target)
            .map(|(go, target)| Rc::new(move || go(target)) as Rc<dyn Fn()>);
        card.append(&clickable(&content, action));
    }
    if let Some(text) = more(shown.hidden) {
        card.append(&note(&text));
    }
    card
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

/// A card whose chip and edge say whether the cached GitHub data is fresh
/// (green), needs attention (amber) or has a problem (red).
fn github_card(line: &GithubLine) -> Card {
    let (chip_class, card_class) = match line.tone {
        GithubTone::Fresh => ("chip-live", "dl-source-live"),
        GithubTone::Attention => ("chip-cached", "dl-source-cached"),
        GithubTone::Problem => ("sev-problem", "dl-source-problem"),
    };
    let card = Card::plain("GitHub", Some((&line.chip, chip_class)));
    card.widget().add_css_class(card_class);
    if line.tone == GithubTone::Attention {
        card.widget().add_css_class("dl-stale");
    }
    card
}

/// The style class for a concern's urgency (a coloured edge or chip).
pub(super) fn severity_class(severity: Severity) -> &'static str {
    match severity {
        Severity::Problem => "sev-problem",
        Severity::Attention => "sev-attention",
        Severity::Notice => "sev-notice",
    }
}

// ---------- small widgets ----------

/// A card titled `title`. The first word of `caption` (`Live`, `Stored here`,
/// `Cached`) says what kind of information it holds and colours the card;
/// anything after it is said in small text inside.
pub(super) fn section(title: &str, caption: &str) -> Card {
    let (label, rest) = overview::split_caption(caption);
    let card = Card::new(title, Source::of_label(label), label);
    if let Some(rest) = rest {
        card.append(&left(rest, &["dl-meta", "dl-card-note"]));
    }
    card
}

/// The top row of numbers.
fn tiles_row(tiles: &[overview::Tile]) -> gtk::Box {
    let row = gtk::Box::builder().spacing(16).homogeneous(true).build();
    for tile in tiles {
        let widget = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(1)
            .css_classes(["dl-tile", tile.tone.class()])
            .build();
        widget.append(&left(tile.label, &["dl-tile-label"]));
        widget.append(&left(&tile.value, &["dl-tile-value"]));
        widget.append(&left(&tile.note, &["dl-meta"]));
        row.append(&widget);
    }
    row
}

fn column() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(16)
        .valign(gtk::Align::Start)
        .build()
}

/// A thin line between two rows of a card.
pub(super) fn rule() -> gtk::Widget {
    gtk::Separator::builder()
        .orientation(gtk::Orientation::Horizontal)
        .margin_start(8)
        .margin_end(8)
        .css_classes(["dl-rule"])
        .build()
        .upcast()
}

pub(super) fn left(text: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .css_classes(classes.to_vec())
        .build()
}

/// A line of explanation or an empty state inside a card.
pub(super) fn note(text: &str) -> gtk::Widget {
    left(text, &["dl-meta", "dl-card-note"]).upcast()
}

/// A commit: its subject, then a chip with the repository it was found in
/// and the rest in small type.
pub(super) fn commit_content(row: &overview::CommitRow) -> gtk::Box {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(8)
        .margin_end(8)
        .build();
    content.append(&left(&row.subject, &["dl-row-title"]));
    let line = gtk::Box::builder().spacing(8).build();
    let place = chip(&row.place, "sev-notice");
    place.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    place.set_max_width_chars(28);
    place.set_tooltip_text(Some(&row.place));
    line.append(&place);
    let detail = left(&row.detail, &["dl-meta"]);
    detail.set_hexpand(true);
    line.append(&detail);
    content.append(&line);
    content
}

pub(super) fn item_content(title: &str, detail: &str) -> gtk::Box {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(8)
        .margin_end(8)
        .build();
    content.append(&left(title, &["dl-row-title"]));
    content.append(&left(detail, &["dl-meta"]));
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
