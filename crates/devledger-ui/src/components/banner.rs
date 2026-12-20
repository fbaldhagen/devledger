use gtk4 as gtk;
use gtk4::prelude::*;

use super::icon::first_available;

/// What a banner message is about; decides its colour and icon (ADR 0036).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Something failed or was refused.
    Error,
    /// Something happened, or a hint ("Entry saved.").
    Info,
}

impl Kind {
    /// The classes the message strip carries (styled in `style.rs`).
    #[must_use]
    pub const fn classes(self) -> [&'static str; 2] {
        match self {
            Self::Error => ["dl-banner", "banner-error"],
            Self::Info => ["dl-banner", "banner-info"],
        }
    }

    const fn icons(self) -> &'static [&'static str] {
        match self {
            Self::Error => &["dialog-error-symbolic", "dialog-warning-symbolic"],
            Self::Info => &["dialog-information-symbolic", "emblem-ok-symbolic"],
        }
    }

    /// What a screen reader is told before the message.
    #[must_use]
    pub const fn spoken(self) -> &'static str {
        match self {
            Self::Error => "Error",
            Self::Info => "Notice",
        }
    }
}

/// A dismissible message strip shown at the top of the window.
#[derive(Debug, Clone)]
pub struct Banner {
    revealer: gtk::Revealer,
    strip: gtk::Box,
    icon: gtk::Image,
    label: gtk::Label,
}

impl Banner {
    #[must_use]
    pub fn new() -> Self {
        let icon = gtk::Image::builder().valign(gtk::Align::Center).build();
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
            .spacing(10)
            .css_classes(Kind::Info.classes())
            .build();
        strip.append(&icon);
        strip.append(&label);
        strip.append(&close);

        let revealer = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .child(&strip)
            .build();
        let banner = Self {
            revealer,
            strip,
            icon,
            label,
        };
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
        self.show(message, Kind::Error);
    }

    /// Shows `message` as neutral information.
    pub fn show_info(&self, message: &str) {
        self.show(message, Kind::Info);
    }

    pub fn hide(&self) {
        self.revealer.set_reveal_child(false);
    }

    fn show(&self, message: &str, kind: Kind) {
        self.strip.set_css_classes(&kind.classes());
        self.icon.set_icon_name(Some(first_available(kind.icons())));
        self.label.set_text(message);
        self.strip
            .update_property(&[gtk::accessible::Property::Description(kind.spoken())]);
        self.revealer.set_reveal_child(true);
    }
}

impl Default for Banner {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_and_a_notice_look_different_but_share_the_strip() {
        assert_ne!(Kind::Error.classes(), Kind::Info.classes());
        assert_eq!(Kind::Error.classes()[0], Kind::Info.classes()[0]);
        assert_eq!(Kind::Error.classes()[1], "banner-error");
        assert_eq!(Kind::Info.classes()[1], "banner-info");
    }

    #[test]
    fn the_two_kinds_are_told_apart_without_colour() {
        assert_ne!(Kind::Error.spoken(), Kind::Info.spoken());
        assert_ne!(Kind::Error.icons()[0], Kind::Info.icons()[0]);
    }
}
