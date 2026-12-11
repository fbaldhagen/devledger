//! The "Show…" button in the header of the Recent commits card.
//!
//! The popover is rebuilt from the current settings each time it opens and
//! nothing happens while it is open: a choice is saved and applied once, when
//! the menu closes, and only if something changed. Reading commits starts Git
//! processes, so a tick must not start one.

use std::cell::RefCell;
use std::rc::Rc;

use devledger_application::overview::{
    COMMITS_PER_CHECKOUT_CHOICES, RECENT_COMMITS_CHOICES, RecentCommitSettings,
};
use gtk4 as gtk;
use gtk4::prelude::*;

use crate::commit_menu::{MenuState, SourceChoice, per_checkout_labels, position, total_labels};

/// What the menu is built from when it opens.
pub(super) struct MenuInput {
    pub settings: RecentCommitSettings,
    pub choices: Vec<SourceChoice>,
}

/// One open menu: the settings it started from and what it now says.
struct Open {
    initial: RecentCommitSettings,
    state: Rc<RefCell<MenuState>>,
}

/// The button. `input` is asked each time the menu opens (it may answer
/// `None` while nothing is loaded); `apply` receives the new settings when a
/// closed menu differs from how it opened.
pub(super) fn button(
    input: Rc<dyn Fn() -> Option<MenuInput>>,
    apply: Rc<dyn Fn(RecentCommitSettings)>,
) -> gtk::MenuButton {
    let popover = gtk::Popover::new();
    let open: Rc<RefCell<Option<Open>>> = Rc::new(RefCell::new(None));

    popover.connect_show({
        let (open, popover) = (Rc::clone(&open), popover.clone());
        move |_| {
            let Some(input) = input() else {
                popover.set_child(None::<&gtk::Widget>);
                *open.borrow_mut() = None;
                return;
            };
            let state = Rc::new(RefCell::new(MenuState::new(
                &input.settings,
                &input.choices,
            )));
            popover.set_child(Some(&content(&state, &input.choices)));
            // Compared as the menu would write it, so a stale id in the old
            // setting does not count as a change by itself.
            let initial = state.borrow().settings();
            *open.borrow_mut() = Some(Open { initial, state });
        }
    });
    popover.connect_closed(move |_| {
        let Some(Open { initial, state }) = open.borrow_mut().take() else {
            return;
        };
        let now = state.borrow().settings();
        if now != initial {
            apply(now);
        }
    });

    let button = gtk::MenuButton::builder()
        .label("Show…")
        .popover(&popover)
        .valign(gtk::Align::Center)
        .tooltip_text("Choose how many commits to list, and from which repositories")
        .build();
    button.update_property(&[gtk::accessible::Property::Label(
        "Choose which recent commits to show",
    )]);
    button
}

fn content(state: &Rc<RefCell<MenuState>>, choices: &[SourceChoice]) -> gtk::Box {
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .width_request(320)
        .build();
    root.append(
        &gtk::Label::builder()
            .label("Recent commits")
            .xalign(0.0)
            .css_classes(["dl-row-title"])
            .build(),
    );

    let (settings, all) = {
        let state = state.borrow();
        (state.settings(), state.is_all())
    };

    let per_checkout = dropdown(
        &per_checkout_labels(),
        position(&COMMITS_PER_CHECKOUT_CHOICES, settings.per_checkout()),
    );
    per_checkout.connect_selected_notify({
        let state = Rc::clone(state);
        move |menu| {
            if let Some(n) = COMMITS_PER_CHECKOUT_CHOICES.get(menu.selected() as usize) {
                state.borrow_mut().set_per_checkout(*n);
            }
        }
    });
    root.append(&labelled("From each repository", &per_checkout));

    let total = dropdown(
        &total_labels(),
        position(&RECENT_COMMITS_CHOICES, settings.total()),
    );
    total.connect_selected_notify({
        let state = Rc::clone(state);
        move |menu| {
            if let Some(n) = RECENT_COMMITS_CHOICES.get(menu.selected() as usize) {
                state.borrow_mut().set_total(*n);
            }
        }
    });
    root.append(&labelled("Listed in all", &total));

    let scope = dropdown(
        &[
            "All repositories".to_owned(),
            "Only those I tick".to_owned(),
        ],
        Some(usize::from(!all)),
    );
    root.append(&labelled("Read from", &scope));

    let ticks = tick_list(state, choices);
    let hint = gtk::Label::builder()
        .label("A repository you add later is not included by itself.")
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dl-meta"])
        .visible(!all)
        .build();
    ticks.set_visible(!all);
    scope.connect_selected_notify({
        let (state, ticks, hint) = (Rc::clone(state), ticks.clone(), hint.clone());
        move |menu| {
            let all = menu.selected() == 0;
            state.borrow_mut().set_all(all);
            ticks.set_visible(!all);
            hint.set_visible(!all);
        }
    });
    root.append(&ticks);
    root.append(&hint);
    root.append(
        &gtk::Label::builder()
            .label("Applies when this menu closes.")
            .xalign(0.0)
            .css_classes(["dl-meta"])
            .build(),
    );
    root
}

/// One tick box per checkout, in a scroller so hundreds do not make the
/// menu taller than the window.
fn tick_list(state: &Rc<RefCell<MenuState>>, choices: &[SourceChoice]) -> gtk::ScrolledWindow {
    let list = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .build();
    for choice in choices {
        let label = gtk::Label::builder()
            .label(&choice.label)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .max_width_chars(40)
            .build();
        let check = gtk::CheckButton::builder()
            .child(&label)
            .active(state.borrow().is_ticked(choice.id))
            .tooltip_text(&choice.label)
            .build();
        let id = choice.id;
        check.connect_toggled({
            let state = Rc::clone(state);
            move |check| state.borrow_mut().set_ticked(id, check.is_active())
        });
        list.append(&check);
    }
    gtk::ScrolledWindow::builder()
        .child(&list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(220)
        .build()
}

fn dropdown(labels: &[String], selected: Option<usize>) -> gtk::DropDown {
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let menu = gtk::DropDown::from_strings(&labels);
    if let Some(index) = selected.and_then(|index| u32::try_from(index).ok()) {
        menu.set_selected(index);
    }
    menu
}

fn labelled(text: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::builder().spacing(10).build();
    row.append(
        &gtk::Label::builder()
            .label(text)
            .xalign(0.0)
            .hexpand(true)
            .build(),
    );
    row.append(widget);
    row
}
