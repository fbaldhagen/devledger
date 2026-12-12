//! Next actions, shared by the project, repository, journal and decision
//! views. Each view tells the panel which actions to show and which links a
//! new action starts with; everything else lives here.
//!
//! The panel has two pages. The **list** shows each action's title, status
//! and links; opening one swaps the panel to the **reader**, which shows the
//! details as safe Markdown, the links as buttons, and Edit, Delete and
//! Mark as Done. Editing happens in a dialog with a Markdown box and Preview.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::Entry as MapEntry;
use std::rc::Rc;

use devledger_application::ports::ActionScope;
use devledger_application::{AppServices, ApplicationResult};
use devledger_domain::next_actions::{ActionStatus, NextAction, NextActionId, NextActionInput};
use devledger_domain::projects::ProjectId;
use devledger_domain::repositories::RepositoryId;
use gtk4 as gtk;
use gtk4::prelude::*;
use gtk4::{gio, glib};

use super::{clear_list, heading, parent_window};
use crate::actions::{self, Names, RepositoryChoices, RepositoryEdit};
use crate::board::decision_label;
use crate::components::{FieldSpec, FormSpec, present_form};
use crate::context::UiContext;
use crate::errors::user_message;
use crate::format;
use crate::markdown_view::MarkdownView;

/// What the panel is showing actions for.
#[derive(Debug, Clone)]
pub struct PanelContext {
    pub scope: ActionScope,
    /// The links a new action starts with (title and description are blank).
    pub links: NextActionInput,
}

pub struct NextActionsPanel {
    root: gtk::Box,
    inner: Rc<Inner>,
}

struct Inner {
    ctx: UiContext,
    root: gtk::Box,
    pages: gtk::Stack,
    summary: gtk::Label,
    toggle: gtk::CheckButton,
    new_button: gtk::Button,
    list: gtk::ListBox,
    frame: gtk::Frame,
    empty: gtk::Label,
    reader: Reader,
    context: RefCell<Option<PanelContext>>,
    loaded: RefCell<Vec<NextAction>>,
    names: RefCell<Names>,
    /// The action each list row stands for, in row order.
    shown: RefCell<Vec<NextActionId>>,
    /// The action the reader is showing, if it is showing one.
    open: Cell<Option<NextActionId>>,
    generation: Cell<u64>,
}

/// The widgets of the reader page.
struct Reader {
    page: gtk::Box,
    back: gtk::Button,
    toggle: gtk::Button,
    edit: gtk::Button,
    delete: gtk::Button,
    title: gtk::Label,
    meta: gtk::Label,
    links: gtk::Box,
    body: MarkdownView,
    body_frame: gtk::Box,
    hint: gtk::Label,
}

impl Reader {
    fn new(ctx: &UiContext) -> Self {
        // A button with an icon and a label needs its own content box: setting
        // both on the button shows only the icon.
        let back_content = gtk::Box::builder().spacing(6).build();
        back_content.append(&gtk::Image::from_icon_name("go-previous-symbolic"));
        back_content.append(&gtk::Label::new(Some("All actions")));
        let back = gtk::Button::builder()
            .child(&back_content)
            .tooltip_text("Back to the list")
            .css_classes(["flat"])
            .build();
        back.update_property(&[gtk::accessible::Property::Label("Back to all next actions")]);
        let toggle = gtk::Button::with_label("Mark as Done");
        let edit = gtk::Button::builder()
            .label("Edit…")
            .tooltip_text("Edit this action")
            .build();
        let delete = gtk::Button::builder()
            .icon_name("user-trash-symbolic")
            .tooltip_text("Delete this action")
            .build();
        delete.update_property(&[gtk::accessible::Property::Label("Delete this next action")]);

        let bar = gtk::Box::builder()
            .spacing(8)
            .css_classes(["dl-card-header"])
            .build();
        bar.append(&back);
        bar.append(&gtk::Box::builder().hexpand(true).build());
        bar.append(&toggle);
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
        // One link per line: up to four, each left-aligned. (A wrapping
        // FlowBox mis-measured a short row of buttons.)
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
            toggle,
            edit,
            delete,
            title,
            meta,
            links,
            body,
            body_frame,
            hint,
        }
    }
}

impl NextActionsPanel {
    pub fn new(ctx: &UiContext) -> Self {
        let summary = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["dl-meta"])
            .build();
        let toggle = gtk::CheckButton::builder()
            .label("Show completed")
            .valign(gtk::Align::Center)
            .build();
        let new_button = gtk::Button::with_label("New Next Action…");
        let header = gtk::Box::builder()
            .spacing(8)
            .css_classes(["dl-card-header"])
            .build();
        header.append(&heading("Next actions"));
        header.append(&summary);
        header.append(&toggle);
        header.append(&new_button);

        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        let frame = gtk::Frame::builder()
            .child(&list)
            .visible(false)
            .css_classes(["dl-bare"])
            .build();
        let empty = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["dl-meta", "dl-card-note"])
            .build();

        let list_page = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        list_page.append(&header);
        list_page.append(&empty);
        list_page.append(&frame);

        let reader = Reader::new(ctx);
        let pages = gtk::Stack::builder()
            .hhomogeneous(true)
            .vhomogeneous(false)
            .build();
        pages.add_named(&list_page, Some("list"));
        pages.add_named(&reader.page, Some("reader"));

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["dl-card"])
            .build();
        root.append(&pages);

        let inner = Rc::new(Inner {
            ctx: ctx.clone(),
            root: root.clone(),
            pages,
            summary,
            toggle,
            new_button,
            list,
            frame,
            empty,
            reader,
            context: RefCell::new(None),
            loaded: RefCell::new(Vec::new()),
            names: RefCell::new(Names::default()),
            shown: RefCell::new(Vec::new()),
            open: Cell::new(None),
            generation: Cell::new(0),
        });
        Inner::wire(&inner);
        Self { root, inner }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows the actions in `context` and loads them.
    pub fn show(&self, context: PanelContext) {
        // Showing the same place again (a refresh) keeps the reader open;
        // showing another place starts at its list.
        let same = self
            .inner
            .context
            .borrow()
            .as_ref()
            .is_some_and(|old| old.scope == context.scope);
        if !same {
            self.inner.close_reader();
        }
        *self.inner.context.borrow_mut() = Some(context);
        self.inner.reload();
    }
}

impl Inner {
    fn wire(this: &Rc<Self>) {
        this.toggle.connect_toggled({
            let this = Rc::clone(this);
            move |_| this.render()
        });
        this.new_button.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.new_action()
        });
        this.list.connect_row_activated({
            let this = Rc::clone(this);
            move |_, row| {
                let id = usize::try_from(row.index())
                    .ok()
                    .and_then(|index| this.shown.borrow().get(index).copied());
                if let Some(id) = id {
                    this.open_reader(id);
                }
            }
        });
        this.reader.back.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.close_reader()
        });
        this.reader.toggle.connect_clicked({
            let this = Rc::clone(this);
            move |_| {
                let Some(action) = this.open.get().and_then(|id| this.find(id)) else {
                    return;
                };
                let status = match action.status() {
                    ActionStatus::Open => ActionStatus::Done,
                    ActionStatus::Done => ActionStatus::Open,
                };
                this.set_status(action.id, status);
            }
        });
        this.reader.edit.connect_clicked({
            let this = Rc::clone(this);
            move |_| {
                if let Some(id) = this.open.get() {
                    this.edit_action(id);
                }
            }
        });
        this.reader.delete.connect_clicked({
            let this = Rc::clone(this);
            move |_| {
                if let Some(id) = this.open.get() {
                    this.confirm_delete(id);
                }
            }
        });
    }

    /// Shows the reader on `id`.
    fn open_reader(self: &Rc<Self>, id: NextActionId) {
        let Some(action) = self.find(id) else {
            return;
        };
        self.open.set(Some(id));
        self.render_reader(&action);
        self.pages.set_visible_child_name("reader");
        self.reader.back.grab_focus();
    }

    /// Back to the list.
    fn close_reader(&self) {
        self.open.set(None);
        self.pages.set_visible_child_name("list");
    }

    fn render_reader(self: &Rc<Self>, action: &NextAction) {
        let reader = &self.reader;
        let done = action.status() == ActionStatus::Done;
        reader.title.set_text(action.title.as_str());
        if done {
            reader.title.add_css_class("dim-label");
        } else {
            reader.title.remove_css_class("dim-label");
        }
        reader
            .meta
            .set_text(&actions::reader_lines(action, &format::timestamp).join(" · "));
        reader
            .toggle
            .set_label(actions::toggle_label(action.status()));

        while let Some(child) = reader.links.first_child() {
            reader.links.remove(&child);
        }
        for link in actions::action_links(action, &self.names.borrow()) {
            let button = gtk::Button::builder()
                .label(&link.label)
                .tooltip_text("Open")
                .halign(gtk::Align::Start)
                .css_classes(["flat"])
                .build();
            let (ctx, target) = (self.ctx.clone(), link.target);
            button.connect_clicked(move |_| ctx.navigate(target));
            reader.links.append(&button);
        }
        reader
            .links
            .set_visible(reader.links.first_child().is_some());

        let (text, is_markdown) = actions::description_or_hint(&action.description);
        if is_markdown {
            reader.body.set_markdown(text);
        }
        reader.body_frame.set_visible(is_markdown);
        reader.hint.set_text(text);
        reader.hint.set_visible(!is_markdown);
    }

    fn reload(self: &Rc<Self>) {
        let Some(scope) = self.context.borrow().as_ref().map(|c| c.scope) else {
            return;
        };
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        let this = Rc::clone(self);
        self.ctx.call(
            move |services| read_actions(services, scope),
            move |result| {
                if this.generation.get() != generation {
                    return; // a newer load superseded this one
                }
                match result {
                    Ok((list, names)) => {
                        let open = this.open.get();
                        if open.is_some() && !actions::reader_survives(open, &list) {
                            this.close_reader(); // deleted or moved elsewhere
                        }
                        *this.loaded.borrow_mut() = list;
                        *this.names.borrow_mut() = names;
                        this.render();
                        if let Some(action) = this.open.get().and_then(|id| this.find(id)) {
                            this.render_reader(&action);
                        }
                    }
                    Err(error) => this.ctx.banner().show_error(&user_message(&error)),
                }
            },
        );
    }

    fn render(self: &Rc<Self>) {
        let loaded = self.loaded.borrow();
        let show_completed = self.toggle.is_active();
        let shown = actions::visible(&loaded, show_completed);
        let hidden = loaded.len() - shown.len();

        self.summary.set_text(&actions::summary(&loaded));
        self.toggle.set_visible(hidden > 0 || show_completed);
        self.toggle
            .set_tooltip_text(Some(&actions::completed_label(&loaded)));

        clear_list(&self.list);
        *self.shown.borrow_mut() = shown.iter().map(|a| a.id).collect();
        for action in &shown {
            self.list.append(&self.action_row(action));
        }
        self.frame.set_visible(!shown.is_empty());
        self.empty.set_visible(shown.is_empty());
        self.empty.set_text(actions::empty_text(hidden > 0));
    }

    fn action_row(self: &Rc<Self>, action: &NextAction) -> gtk::Box {
        let row = actions::row(action, &self.names.borrow(), &format::timestamp);
        let id = action.id;

        let check = gtk::CheckButton::builder()
            .active(row.done)
            .valign(gtk::Align::Center)
            .tooltip_text(if row.done {
                "Mark as not done"
            } else {
                "Mark as done"
            })
            .build();
        check.update_property(&[gtk::accessible::Property::Label(&row.title)]);
        check.connect_toggled({
            let this = Rc::clone(self);
            move |button| {
                let status = if button.is_active() {
                    ActionStatus::Done
                } else {
                    ActionStatus::Open
                };
                this.set_status(id, status);
            }
        });

        let title = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .hexpand(true)
            .build();
        let escaped = glib::markup_escape_text(&row.title);
        if row.done {
            title.set_markup(&format!("<s>{escaped}</s>"));
            title.add_css_class("dim-label");
        } else {
            title.set_text(&row.title);
        }
        let detail = gtk::Label::builder()
            .label(&row.detail)
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dim-label", "caption"])
            .build();
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .build();
        text.append(&title);
        text.append(&detail);
        if !row.links.is_empty() {
            text.append(
                &gtk::Label::builder()
                    .label(&row.links)
                    .xalign(0.0)
                    .wrap(true)
                    .css_classes(["dim-label", "caption"])
                    .build(),
            );
        }

        let edit = icon_button("document-edit-symbolic", "Edit", &row.title);
        edit.connect_clicked({
            let this = Rc::clone(self);
            move |_| this.edit_action(id)
        });
        let delete = icon_button("user-trash-symbolic", "Delete", &row.title);
        delete.connect_clicked({
            let this = Rc::clone(self);
            move |_| this.confirm_delete(id)
        });

        let line = gtk::Box::builder()
            .spacing(8)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(8)
            .margin_end(8)
            .build();
        line.append(&check);
        line.append(&text);
        line.append(&edit);
        line.append(&delete);
        line
    }

    fn find(&self, id: NextActionId) -> Option<NextAction> {
        self.loaded.borrow().iter().find(|a| a.id == id).cloned()
    }

    fn set_status(self: &Rc<Self>, id: NextActionId, status: ActionStatus) {
        let this = Rc::clone(self);
        self.ctx.call(
            move |services| services.next_actions.set_status(id, status),
            move |result| {
                if let Err(error) = result {
                    this.ctx.banner().show_error(&user_message(&error));
                }
                // Reload either way: on failure this puts the box back.
                this.reload();
            },
        );
    }

    /// Reads what the repository drop-down needs, then calls `done` with the
    /// choices: the project's repositories, plus `current` if the project
    /// does not list it. `done` gets `None` when there is no project (nothing
    /// to choose from) or the lookup failed, and the form is then shown
    /// without the drop-down.
    fn with_repository_choices(
        self: &Rc<Self>,
        project: Option<ProjectId>,
        current: Option<RepositoryId>,
        done: impl FnOnce(Option<RepositoryChoices>) + 'static,
    ) {
        let Some(project) = project else {
            done(None);
            return;
        };
        self.ctx.call(
            move |services| -> ApplicationResult<RepositoryChoices> {
                let listed: Vec<(RepositoryId, String)> = services
                    .projects
                    .project_repositories(project)?
                    .into_iter()
                    .map(|linked| (linked.repository.id, linked.repository.name.to_string()))
                    .collect();
                let named = match current {
                    Some(id) => {
                        let repository = services.repositories.get_repository(id)?;
                        Some((id, repository.name.to_string()))
                    }
                    None => None,
                };
                Ok(actions::repository_choices(&listed, named))
            },
            move |result| match result {
                Ok(choices) => done(Some(choices)),
                Err(error) => {
                    tracing::warn!(%error, "could not list repositories for the picker");
                    done(None);
                }
            },
        );
    }

    fn new_action(self: &Rc<Self>) {
        let Some(links) = self.context.borrow().as_ref().map(|c| c.links.clone()) else {
            return;
        };
        let this = Rc::clone(self);
        self.with_repository_choices(links.project, links.repository, move |choices| {
            this.present_new_action(links, choices);
        });
    }

    fn present_new_action(
        self: &Rc<Self>,
        links: NextActionInput,
        choices: Option<RepositoryChoices>,
    ) {
        let mut fields = vec![
            FieldSpec::single_line("What needs doing?", ""),
            FieldSpec::markdown("Details (Markdown, optional)", ""),
        ];
        if let Some(choices) = &choices {
            fields.push(FieldSpec::choice_selected(
                "Repository (optional)",
                choices.labels(),
                choices.selected(),
            ));
        }
        let spec = FormSpec {
            title: "New Next Action",
            submit_label: "Add",
            fields,
        };
        let this = Rc::clone(self);
        present_form(
            parent_window(&self.root).as_ref(),
            &spec,
            move |values, completion| {
                let mut input = links.clone();
                input.title.clone_from(&values[0]);
                input.description.clone_from(&values[1]);
                input.status = ActionStatus::Open;
                if let Some(choices) = &choices {
                    input.repository = choices.chosen(&values[2]);
                }
                let this = Rc::clone(&this);
                this.ctx.clone().call(
                    move |services| services.next_actions.create(&input),
                    move |result| match result {
                        Ok(_) => {
                            completion.success();
                            this.reload();
                        }
                        Err(error) => completion.failure(&user_message(&error)),
                    },
                );
            },
        );
    }

    fn edit_action(self: &Rc<Self>, id: NextActionId) {
        let Some(action) = self.find(id) else {
            return;
        };
        let original = action.to_input();
        let this = Rc::clone(self);
        self.with_repository_choices(original.project, original.repository, move |choices| {
            this.present_edit_action(id, original, choices);
        });
    }

    fn present_edit_action(
        self: &Rc<Self>,
        id: NextActionId,
        original: NextActionInput,
        choices: Option<RepositoryChoices>,
    ) {
        let mut fields = vec![
            FieldSpec::single_line("What needs doing?", original.title.clone()),
            FieldSpec::markdown("Details (Markdown, optional)", original.description.clone()),
        ];
        if let Some(choices) = &choices {
            fields.push(FieldSpec::choice_selected(
                "Repository (optional)",
                choices.labels(),
                choices.selected(),
            ));
        }
        let spec = FormSpec {
            title: "Edit Next Action",
            submit_label: "Save",
            fields,
        };
        let this = Rc::clone(self);
        present_form(
            parent_window(&self.root).as_ref(),
            &spec,
            move |values, completion| {
                let repository = choices.as_ref().map_or(RepositoryEdit::Keep, |choices| {
                    RepositoryEdit::Set(choices.chosen(&values[2]))
                });
                let input = actions::apply_edit(&original, &values[0], &values[1], repository);
                let this = Rc::clone(&this);
                this.ctx.clone().call(
                    move |services| services.next_actions.update(id, &input),
                    move |result| match result {
                        Ok(_) => {
                            completion.success();
                            this.reload();
                        }
                        Err(error) => completion.failure(&user_message(&error)),
                    },
                );
            },
        );
    }

    fn confirm_delete(self: &Rc<Self>, id: NextActionId) {
        let Some(action) = self.find(id) else {
            return;
        };
        let dialog = gtk::AlertDialog::builder()
            .message("Delete this next action?")
            .detail(format!(
                "“{}” will be deleted. This cannot be undone.",
                action.title
            ))
            .buttons(["Cancel", "Delete"])
            .cancel_button(0)
            .default_button(0)
            .modal(true)
            .build();
        let this = Rc::clone(self);
        dialog.choose(
            parent_window(&self.root).as_ref(),
            gio::Cancellable::NONE,
            move |answer| {
                if answer.is_ok_and(|button| button == 1) {
                    this.delete(id);
                }
            },
        );
    }

    fn delete(self: &Rc<Self>, id: NextActionId) {
        let this = Rc::clone(self);
        self.ctx.call(
            move |services| services.next_actions.delete(id),
            move |result| {
                match result {
                    Ok(()) => this.ctx.banner().show_info("Next action deleted."),
                    Err(error) => this.ctx.banner().show_error(&user_message(&error)),
                }
                this.reload();
            },
        );
    }
}

fn icon_button(icon: &str, tooltip: &str, subject: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&format!(
        "{tooltip} “{subject}”"
    ))]);
    button
}

/// Reads the actions in `scope` and the names their links need. A name that
/// cannot be read is left out (the link then shows a plain word).
fn read_actions(
    services: &AppServices,
    scope: ActionScope,
) -> ApplicationResult<(Vec<NextAction>, Names)> {
    let list = services.next_actions.list(scope)?;
    let mut names = Names::default();
    for action in &list {
        if let Some(id) = action.project {
            if let MapEntry::Vacant(slot) = names.projects.entry(id) {
                if let Ok(project) = services.projects.get_project(id) {
                    slot.insert(project.name.to_string());
                }
            }
        }
        if let Some(id) = action.repository {
            if let MapEntry::Vacant(slot) = names.links.repositories.entry(id) {
                if let Ok(repository) = services.repositories.get_repository(id) {
                    slot.insert(repository.name.to_string());
                }
            }
        }
        if let Some(id) = action.journal_entry {
            if let MapEntry::Vacant(slot) = names.links.entries.entry(id) {
                if let Ok(Some(entry)) = services.journal.get(id) {
                    slot.insert(entry.title.to_string());
                }
            }
        }
        if let Some(id) = action.decision {
            if let MapEntry::Vacant(slot) = names.links.decisions.entry(id) {
                if let Ok(Some(decision)) = services.decisions.get(id) {
                    slot.insert(decision_label(&decision));
                }
            }
        }
    }
    Ok((list, names))
}

/// The panel in a scroller that never grows past a generous height, for
/// readers whose main content (a note, a decision) needs the room.
pub(super) fn compact(panel: &NextActionsPanel) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(panel.widget())
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(actions::COMPACT_MAX_HEIGHT)
        .margin_top(6)
        .build()
}
