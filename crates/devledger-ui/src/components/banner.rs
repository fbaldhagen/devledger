use gtk4 as gtk;
use gtk4::prelude::*;

/// A dismissible message strip shown at the top of the window.
#[derive(Debug, Clone)]
pub struct Banner {
    revealer: gtk::Revealer,
    label: gtk::Label,
}

impl Banner {
    #[must_use]
    pub fn new() -> Self {
        let label = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .selectable(true)
            .build();
        let close = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text("Dismiss")
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        close.update_property(&[gtk::accessible::Property::Label("Dismiss message")]);

        let strip = gtk::Box::builder()
            .spacing(8)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(12)
            .margin_end(6)
            .build();
        strip.append(&label);
        strip.append(&close);

        let revealer = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .child(&strip)
            .build();
        let banner = Self { revealer, label };
        close.connect_clicked({
            let banner = banner.clone();
            move |_| banner.hide()
        });
        banner
    }

    #[must_use]
    pub fn widget(&self) -> &gtk::Revealer {
        &self.revealer
    }

    /// Shows `message` as an error, replacing any current message.
    pub fn show_error(&self, message: &str) {
        self.show(message, "error");
    }

    /// Shows `message` as neutral information.
    pub fn show_info(&self, message: &str) {
        self.show(message, "dim-label");
    }

    pub fn hide(&self) {
        self.revealer.set_reveal_child(false);
    }

    fn show(&self, message: &str, css_class: &str) {
        self.label.set_css_classes(&[css_class]);
        self.label.set_text(message);
        self.revealer.set_reveal_child(true);
    }
}

impl Default for Banner {
    fn default() -> Self {
        Self::new()
    }
}
