//! Cards and chips: the shared vocabulary that groups related content on a
//! page and says where it came from.
//!
//! A card is a raised surface with a header (title, optional chip) and a body.
//! A chip is a small coloured label. Both are styled in `style.rs`; the
//! classes they use are listed in [`STYLED_CLASSES`] so a test can keep the
//! two in step.

use gtk4 as gtk;
use gtk4::prelude::*;

/// Where a card's information comes from, shown as a colour on its header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Read from the local machine just now.
    Live,
    /// DevLedger's own data.
    Stored,
    /// Remote data as last fetched; may be out of date.
    Cached,
}

impl Source {
    /// The source a chip label stands for: `Live`, `Cached`, anything else is
    /// DevLedger's own data.
    #[must_use]
    pub fn of_label(label: &str) -> Self {
        match label {
            "Live" => Self::Live,
            "Cached" => Self::Cached,
            _ => Self::Stored,
        }
    }

    const fn card_class(self) -> &'static str {
        match self {
            Self::Live => "dl-source-live",
            Self::Stored => "dl-source-stored",
            Self::Cached => "dl-source-cached",
        }
    }

    const fn chip_class(self) -> &'static str {
        match self {
            Self::Live => "chip-live",
            Self::Stored => "chip-stored",
            Self::Cached => "chip-cached",
        }
    }
}

/// Every class this module (and the pages built from it) puts on a widget.
#[cfg(test)]
pub const STYLED_CLASSES: [&str; 32] = [
    "dl-card",
    "dl-card-header",
    "dl-card-title",
    "dl-card-body",
    "dl-card-note",
    "dl-source-live",
    "dl-source-stored",
    "dl-source-cached",
    "dl-source-problem",
    "dl-stale",
    "dl-chip",
    "chip-live",
    "chip-stored",
    "chip-cached",
    "sev-problem",
    "sev-attention",
    "sev-notice",
    "dl-row",
    "dl-row-title",
    "dl-meta",
    "dl-rule",
    "dl-tile",
    "dl-tile-value",
    "dl-tile-label",
    "dl-page-title",
    "dl-page-subtitle",
    "tone-good",
    "dl-actionband",
    "dl-destructive",
    "dl-banner",
    "banner-error",
    "banner-info",
];

/// A titled, raised group of rows.
#[derive(Clone)]
pub struct Card {
    root: gtk::Box,
    header: gtk::Box,
    body: gtk::Box,
}

impl Card {
    /// A card with a title, and a chip saying what kind of information it holds.
    #[must_use]
    pub fn new(title: &str, source: Source, caption: &str) -> Self {
        let card = Self::plain(title, Some((caption, source.chip_class())));
        card.root.add_css_class(source.card_class());
        card
    }

    /// A card whose chip is not about where the information comes from.
    #[must_use]
    pub fn plain(title: &str, chip_text: Option<(&str, &str)>) -> Self {
        let header = gtk::Box::builder()
            .spacing(10)
            .css_classes(["dl-card-header"])
            .build();
        header.append(
            &gtk::Label::builder()
                .label(title)
                .xalign(0.0)
                .hexpand(true)
                .wrap(true)
                .css_classes(["dl-card-title"])
                .build(),
        );
        if let Some((text, class)) = chip_text {
            header.append(&chip(text, class));
        }
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["dl-card-body"])
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["dl-card"])
            .build();
        root.append(&header);
        root.append(&body);
        Self { root, header, body }
    }

    /// Puts a control (a button) at the right end of the header.
    pub fn add_action(&self, widget: &impl IsA<gtk::Widget>) {
        self.header.append(widget);
    }

    /// The card to put on the page.
    #[must_use]
    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Adds a row to the body.
    pub fn append(&self, child: &impl IsA<gtk::Widget>) {
        self.body.append(child);
    }
}

/// A small coloured label. `class` is one of the `chip-*` or `sev-*` classes.
#[must_use]
pub fn chip(text: &str, class: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .valign(gtk::Align::Center)
        .css_classes(["dl-chip", class])
        .build()
}

#[cfg(test)]
mod tests {
    use super::Source;

    #[test]
    fn a_caption_label_picks_the_source() {
        assert_eq!(Source::of_label("Live"), Source::Live);
        assert_eq!(Source::of_label("Cached"), Source::Cached);
        assert_eq!(Source::of_label("Stored here"), Source::Stored);
        assert_eq!(Source::of_label("anything else"), Source::Stored);
    }

    #[test]
    fn each_source_has_its_own_card_and_chip_class() {
        let all = [Source::Live, Source::Stored, Source::Cached];
        let cards: std::collections::BTreeSet<_> = all.iter().map(|s| s.card_class()).collect();
        let chips: std::collections::BTreeSet<_> = all.iter().map(|s| s.chip_class()).collect();
        assert_eq!((cards.len(), chips.len()), (3, 3));
    }
}
