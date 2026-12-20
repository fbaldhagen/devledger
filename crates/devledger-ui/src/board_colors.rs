//! How a column's colour looks (ADR 0037): its CSS class, its name in the
//! menu, and the one fixed hue each colour has. The hues are chosen to sit in
//! the middle of the lightness range, so the coloured edge shows against both
//! light and dark column backgrounds; `style.rs` tests that, and that text on
//! the header tint stays readable.

use devledger_domain::kanban::ColumnColor;

/// The class a column carries when it has `color`.
#[must_use]
pub const fn class(color: ColumnColor) -> &'static str {
    match color {
        ColumnColor::Red => "kanban-color-red",
        ColumnColor::Orange => "kanban-color-orange",
        ColumnColor::Yellow => "kanban-color-yellow",
        ColumnColor::Green => "kanban-color-green",
        ColumnColor::Teal => "kanban-color-teal",
        ColumnColor::Blue => "kanban-color-blue",
        ColumnColor::Purple => "kanban-color-purple",
        ColumnColor::Pink => "kanban-color-pink",
    }
}

/// The colour's name as the menu, tooltips and screen readers say it.
#[must_use]
pub const fn label(color: ColumnColor) -> &'static str {
    match color {
        ColumnColor::Red => "Red",
        ColumnColor::Orange => "Orange",
        ColumnColor::Yellow => "Yellow",
        ColumnColor::Green => "Green",
        ColumnColor::Teal => "Teal",
        ColumnColor::Blue => "Blue",
        ColumnColor::Purple => "Purple",
        ColumnColor::Pink => "Pink",
    }
}

/// The colour's hue as red, green, blue bytes.
#[must_use]
pub const fn hue(color: ColumnColor) -> (u8, u8, u8) {
    match color {
        ColumnColor::Red => (0xe0, 0x45, 0x4e),
        ColumnColor::Orange => (0xd9, 0x73, 0x0d),
        ColumnColor::Yellow => (0x9c, 0x8f, 0x00),
        ColumnColor::Green => (0x4a, 0x9e, 0x2e),
        ColumnColor::Teal => (0x1f, 0x9a, 0xa0),
        ColumnColor::Blue => (0x35, 0x84, 0xe4),
        ColumnColor::Purple => (0xa4, 0x5b, 0xbf),
        ColumnColor::Pink => (0xd6, 0x56, 0x8f),
    }
}

/// What a swatch in the menu is called: the colour, or "No color".
#[must_use]
pub const fn choice_label(choice: Option<ColumnColor>) -> &'static str {
    match choice {
        Some(color) => label(color),
        None => "No color",
    }
}

/// The classes of a menu swatch: the base, which colour (or `none`), and
/// `selected` when it is the column's current choice.
#[must_use]
pub fn swatch_classes(choice: Option<ColumnColor>, selected: bool) -> Vec<&'static str> {
    let mut classes = vec!["dl-swatch", class_of(choice).unwrap_or("none")];
    if selected {
        classes.push("selected");
    }
    classes
}

/// The class for a column's colour, or none for a plain column.
#[must_use]
pub fn class_of(color: Option<ColumnColor>) -> Option<&'static str> {
    color.map(class)
}

/// The stylesheet rules for every colour, written out from the table above so
/// the classes and the hues cannot drift apart.
#[must_use]
pub fn rules() -> String {
    use std::fmt::Write as _;
    let mut css = String::new();
    for color in ColumnColor::ALL {
        let (r, g, b) = hue(color);
        let class = class(color);
        let alpha = HEADER_TINT;
        let _ = write!(
            css,
            ".kanban-column.{class} {{ border-color: rgba({r}, {g}, {b}, 0.55); }}\n\
             .kanban-column.{class} .kanban-header {{ background: rgba({r}, {g}, {b}, {alpha}); \
             box-shadow: inset 0 4px 0 rgb({r}, {g}, {b}); }}\n\
             .dl-swatch.{class} {{ background: rgb({r}, {g}, {b}); }}\n",
        );
    }
    css
}

/// How strongly a column's header is tinted with its hue.
pub const HEADER_TINT: f64 = 0.14;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_colour_has_its_own_class_label_and_hue() {
        let mut classes = std::collections::HashSet::new();
        let mut labels = std::collections::HashSet::new();
        let mut hues = std::collections::HashSet::new();
        for color in ColumnColor::ALL {
            assert!(classes.insert(class(color)));
            assert!(labels.insert(label(color)));
            assert!(hues.insert(hue(color)));
            assert!(class(color).starts_with("kanban-color-"));
            // The class is built from the stored name: one cannot change alone.
            assert_eq!(class(color), format!("kanban-color-{}", color.as_str()));
        }
    }

    #[test]
    fn the_menu_swatches_are_named_and_only_the_current_one_is_selected() {
        assert_eq!(choice_label(None), "No color");
        assert_eq!(choice_label(Some(ColumnColor::Pink)), "Pink");
        assert_eq!(swatch_classes(None, false), ["dl-swatch", "none"]);
        assert_eq!(
            swatch_classes(None, true),
            ["dl-swatch", "none", "selected"]
        );
        assert_eq!(
            swatch_classes(Some(ColumnColor::Blue), true),
            ["dl-swatch", "kanban-color-blue", "selected"]
        );
        assert!(!swatch_classes(Some(ColumnColor::Blue), false).contains(&"selected"));
    }

    #[test]
    fn a_plain_column_has_no_colour_class() {
        assert_eq!(class_of(None), None);
        assert_eq!(class_of(Some(ColumnColor::Teal)), Some("kanban-color-teal"));
    }

    #[test]
    fn the_rules_style_every_colour_class_three_ways() {
        let css = rules();
        for color in ColumnColor::ALL {
            let (r, g, b) = hue(color);
            assert_eq!(css.matches(class(color)).count(), 3, "{color:?}");
            assert!(css.contains(&format!("rgb({r}, {g}, {b})")));
        }
        assert_eq!(css.matches('{').count(), css.matches('}').count());
    }
}
