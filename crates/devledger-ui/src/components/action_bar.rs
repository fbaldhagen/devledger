//! The band at the top of a reader or editor page that holds its buttons
//! (ADR 0036). Which button goes where is decided by [`crate::action_roles`].

use gtk4 as gtk;
use gtk4::prelude::*;

use crate::action_roles::{Role, arrange, classes};

/// A band with a quiet caption on the left and the page's buttons on the right.
pub struct ActionBar {
    root: gtk::Box,
}

impl ActionBar {
    /// `caption` says where the person is ("Journal entry", "Editing entry").
    /// Each button's classes are replaced by those of its role.
    #[must_use]
    pub fn new(caption: &str, buttons: &[(&gtk::Button, Role)]) -> Self {
        let root = gtk::Box::builder()
            .spacing(8)
            .css_classes(["dl-actionband"])
            .build();
        root.append(
            &gtk::Label::builder()
                .label(caption)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["dl-field-label"])
                .build(),
        );
        let roles: Vec<Role> = buttons.iter().map(|(_, role)| *role).collect();
        let arrangement = arrange(&roles);
        for (position, index) in arrangement.order.iter().enumerate() {
            let (button, role) = buttons[*index];
            button.set_css_classes(classes(role));
            root.append(button);
            if arrangement.rule_after == Some(position) {
                root.append(&gtk::Separator::new(gtk::Orientation::Vertical));
            }
        }
        Self { root }
    }

    #[must_use]
    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }
}

/// A "Delete" button: the trash icon beside the word, because a button given
/// both an icon name and a label shows only the icon (P54).
#[must_use]
pub fn delete_button(tooltip: &str) -> gtk::Button {
    let content = gtk::Box::builder().spacing(6).build();
    content.append(&gtk::Image::from_icon_name("user-trash-symbolic"));
    content.append(&gtk::Label::new(Some("Delete")));
    gtk::Button::builder()
        .child(&content)
        .tooltip_text(tooltip)
        .build()
}
