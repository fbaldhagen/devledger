//! One project's overview, shown inside the project detail.
//!
//! The same three kinds of information as the global Overview, kept apart in
//! the same way, but scoped to the project: its checkouts are read live (one
//! Git process each), its notes, decisions and follow-ups come from DevLedger's
//! own storage, and nothing is read in the background. The project's next
//! actions have their own checklist panel just below, so they are only
//! counted here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use devledger_application::ApplicationResult;
use devledger_application::overview::{RecentCommitSettings, StoredOverview};
use devledger_domain::common::Timestamp;
use devledger_domain::projects::ProjectId;
use devledger_domain::repositories::LocalCheckout;
use gtk4 as gtk;
use gtk4::prelude::*;

use super::overview::{
    Commits, Live, Navigate, OpenCheckout, attention_row_widget, clear, clickable, commit_content,
    items_section, left, note, plain, rule, section,
};
use crate::bridge::TaskHandle;
use crate::components::Card;
use crate::context::UiContext;
use crate::errors::user_message;
use crate::format;
use crate::overview::{
    self, ProjectSection, UPSTREAM_NOTE, project_empty_text, project_follow_ups_more,
};

/// What a button on one of the project's cards asks for. Each one starts with
/// the project already chosen (ADR 0033).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Create {
    /// Link an existing repository to the project.
    LinkRepository,
    /// Write a journal entry about the project.
    Note,
    /// Record a decision for the project.
    Decision,
}

/// Starts `Create` for a project (the projects view and the window supply it).
pub type CreateFn = Rc<dyn Fn(ProjectId, Create)>;

/// What has arrived so far for the project on show.
struct Data {
    stored: StoredOverview,
    /// The Overview's counts; a project always reads all of its checkouts.
    commit_settings: RecentCommitSettings,
    live: Live,
    commits: Commits,
}

/// The overview section of the project detail.
pub struct ProjectOverviewPanel {
    inner: Rc<Inner>,
}

struct Inner {
    ctx: UiContext,
    root: gtk::Box,
    project: Cell<Option<ProjectId>>,
    generation: Cell<u64>,
    running: RefCell<Option<TaskHandle>>,
    data: RefCell<Option<Data>>,
    navigate: RefCell<Option<Navigate>>,
    open_checkout: RefCell<Option<OpenCheckout>>,
    create: RefCell<Option<CreateFn>>,
}

impl ProjectOverviewPanel {
    pub fn new(ctx: &UiContext) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(16)
            .build();
        Self {
            inner: Rc::new(Inner {
                ctx: ctx.clone(),
                root,
                project: Cell::new(None),
                generation: Cell::new(0),
                running: RefCell::new(None),
                data: RefCell::new(None),
                navigate: RefCell::new(None),
                open_checkout: RefCell::new(None),
                create: RefCell::new(None),
            }),
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.inner.root
    }

    /// Lets rows open the thing they are about.
    pub fn connect(&self, navigate: Navigate, open_checkout: OpenCheckout) {
        *self.inner.navigate.borrow_mut() = Some(navigate);
        *self.inner.open_checkout.borrow_mut() = Some(open_checkout);
    }

    /// Lets the cards' buttons start a new note, decision or repository link.
    /// Without it the cards show no buttons.
    pub fn connect_create(&self, create: CreateFn) {
        *self.inner.create.borrow_mut() = Some(create);
        // Draw again so cards already on screen get their buttons.
        self.inner.render();
    }

    /// Shows `project`'s overview and reads its checkouts again. Whatever was
    /// being read for the previous project is stopped.
    pub fn show(&self, project: ProjectId) {
        self.inner.show(project);
    }

    /// Empties the panel and stops any reading in progress.
    pub fn clear(&self) {
        self.inner.stop();
        self.inner.project.set(None);
        *self.inner.data.borrow_mut() = None;
        clear(&self.inner.root);
    }
}

impl Inner {
    /// Makes anything still arriving obsolete.
    fn stop(&self) {
        self.generation.set(self.generation.get() + 1);
        if let Some(task) = self.running.borrow_mut().take() {
            task.abort();
        }
    }

    fn show(self: &Rc<Self>, project: ProjectId) {
        self.stop();
        let generation = self.generation.get();
        self.project.set(Some(project));
        // Keep what is on screen while it is read again, unless it belongs to
        // another project.
        if self
            .data
            .borrow()
            .as_ref()
            .is_some_and(|data| data.stored.projects.first().map(|p| p.id) != Some(project))
        {
            *self.data.borrow_mut() = None;
            clear(&self.root);
        }

        let this = Rc::clone(self);
        self.ctx.call(
            move |services| -> ApplicationResult<(StoredOverview, RecentCommitSettings)> {
                let stored = services.overview.stored_for_project(project)?;
                let settings = services
                    .preferences
                    .recent_commit_settings()
                    .unwrap_or_default()
                    .with_all_sources();
                Ok((stored, settings))
            },
            move |result| {
                if this.generation.get() != generation {
                    return;
                }
                match result {
                    Ok((stored, settings)) => this.stored_arrived(stored, settings, generation),
                    Err(error) => {
                        *this.data.borrow_mut() = None;
                        clear(&this.root);
                        this.root.append(&note(&user_message(&error)));
                    }
                }
            },
        );
    }

    fn stored_arrived(
        self: &Rc<Self>,
        stored: StoredOverview,
        commit_settings: RecentCommitSettings,
        generation: u64,
    ) {
        let checkouts = stored.checkouts.clone();
        *self.data.borrow_mut() = Some(Data {
            commit_settings,
            live: if checkouts.is_empty() {
                Live::Done(Vec::new())
            } else {
                Live::Reading
            },
            commits: if checkouts.is_empty() {
                Commits::Done(devledger_application::overview::RecentCommits::default())
            } else {
                Commits::Waiting
            },
            stored,
        });
        self.render();
        if !checkouts.is_empty() {
            self.read_live(checkouts, generation);
        }
    }

    /// One Git reading per checkout of the project, then its recent commits.
    fn read_live(self: &Rc<Self>, checkouts: Vec<LocalCheckout>, generation: u64) {
        let Some((stored, settings)) = self
            .data
            .borrow()
            .as_ref()
            .map(|d| (d.stored.clone(), d.commit_settings.clone()))
        else {
            return;
        };
        let this = Rc::clone(self);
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
        clear(&self.root);
        let data = self.data.borrow();
        let Some(data) = data.as_ref() else { return };
        let stored = &data.stored;
        let time = format::timestamp;
        let navigate = self.navigate.borrow().clone();

        let top = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .build();
        top.append(&left("Overview", &["dl-section-title"]));
        top.append(&left(&overview::project_summary(stored), &["dl-meta"]));
        self.root.append(&top);

        let local = self.local_section(data, &time);
        self.add_create(&local, "Link Repository…", Create::LinkRepository);
        self.root.append(local.widget());

        let follow_ups = overview::follow_up_rows(stored, &time);
        self.root.append(
            items_section(
                "Journal follow-ups",
                "Stored here",
                &follow_ups,
                project_follow_ups_more,
                project_empty_text(ProjectSection::FollowUps),
                navigate.as_ref(),
            )
            .widget(),
        );
        let notes = items_section(
            "Recent notes",
            "Stored here · entries naming this project or one of its repositories",
            &plain(overview::recent_note_rows(stored, &time)),
            |_| None,
            project_empty_text(ProjectSection::Notes),
            navigate.as_ref(),
        );
        self.add_create(&notes, "New Note…", Create::Note);
        self.root.append(notes.widget());
        let decisions = items_section(
            "Recent decisions",
            "Stored here",
            &plain(overview::recent_decision_rows(stored, &time)),
            |_| None,
            project_empty_text(ProjectSection::Decisions),
            navigate.as_ref(),
        );
        self.add_create(&decisions, "New Decision…", Create::Decision);
        self.root.append(decisions.widget());
        self.root.append(self.commits_section(data, &time).widget());
    }

    /// Puts a button in the card's header that starts `what` for the project
    /// on show. No button without a hook to start it, or without a project.
    fn add_create(&self, card: &Card, label: &str, what: Create) {
        let (Some(create), Some(project)) = (self.create.borrow().clone(), self.project.get())
        else {
            return;
        };
        let button = gtk::Button::with_label(label);
        button.connect_clicked(move |_| create(project, what));
        card.add_action(&button);
    }

    fn local_section(&self, data: &Data, time: &dyn Fn(Timestamp) -> String) -> Card {
        let stored = &data.stored;
        let (caption, body) = match &data.live {
            Live::Reading => (
                "Live · reading repositories…".to_owned(),
                vec![note("Looking at each local checkout of this project.")],
            ),
            Live::Done(statuses) => {
                let rows = overview::attention_rows(stored, statuses);
                let mut body = vec![note(&overview::project_local_summary(
                    stored.checkouts.len(),
                    &rows,
                ))];
                if !rows.is_empty() {
                    body.push(note(UPSTREAM_NOTE));
                }
                let open = self.open_checkout.borrow().clone();
                for (index, row) in rows.iter().enumerate() {
                    if index > 0 {
                        body.push(rule());
                    }
                    body.push(attention_row_widget(row, open.clone()));
                }
                (
                    overview::project_live_label(stored.checkouts.len(), statuses, time),
                    body,
                )
            }
        };
        let card = section("Local repositories", &caption);
        for widget in body {
            card.append(&widget);
        }
        card
    }

    fn commits_section(&self, data: &Data, time: &dyn Fn(Timestamp) -> String) -> Card {
        let card = section(
            "Recent commits",
            &overview::project_commits_caption(data.stored.checkouts.len(), &data.commit_settings),
        );
        let Commits::Done(result) = &data.commits else {
            card.append(&note("Waiting for the repositories to be read…"));
            return card;
        };
        let rows = overview::commit_rows(&data.stored, &result.commits, time, false);
        if rows.is_empty() {
            card.append(&note(project_empty_text(ProjectSection::Commits)));
        }
        let open = self.open_checkout.borrow().clone();
        for (index, row) in rows.into_iter().enumerate() {
            if index > 0 {
                card.append(&rule());
            }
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
        card
    }
}
