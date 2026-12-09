//! The application's small stylesheet.
//!
//! It only uses the theme's own named colours, so cards and columns follow a
//! light or dark theme (and whatever accent the theme selects) instead of
//! carrying colours of their own.

/// Board styling: columns are a quiet well, tasks are raised cards on it, and
/// the drop classes show where a dragged item will land.
pub const CSS: &str = "
.kanban-column {
    background: shade(@theme_bg_color, 0.96);
    border: 1px solid @borders;
    border-radius: 8px;
}
.kanban-card {
    background: @theme_base_color;
    color: @theme_fg_color;
    border: 1px solid @borders;
    border-radius: 8px;
    padding: 8px 4px 8px 10px;
    box-shadow: 0 1px 2px alpha(black, 0.18);
}
.kanban-card.dragging,
.kanban-column.dragging {
    opacity: 0.45;
}
.kanban-card.drop-before { box-shadow: 0 -4px 0 0 @theme_selected_bg_color; }
.kanban-card.drop-after { box-shadow: 0 4px 0 0 @theme_selected_bg_color; }
.kanban-column.drop-into { box-shadow: inset 0 0 0 2px @theme_selected_bg_color; }
.kanban-column.drop-left { box-shadow: -4px 0 0 0 @theme_selected_bg_color; }
.kanban-column.drop-right { box-shadow: 4px 0 0 0 @theme_selected_bg_color; }
";

/// Installs the stylesheet for every window. GTK must already be initialised.
pub fn install() {
    let Some(display) = gtk4::gdk::Display::default() else {
        return;
    };
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(CSS);
    // The display-wide call is the supported way to style every window of an
    // application; only its replacement for GTK 4.10+ themes is not stable.
    #[allow(deprecated)]
    gtk4::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

#[cfg(test)]
mod tests {
    use super::CSS;

    /// Only classes that the board code actually adds may be styled, and
    /// every one it adds must be styled: a typo on either side is silent.
    #[test]
    fn the_stylesheet_and_the_board_agree_on_class_names() {
        let board = include_str!("views/board.rs");
        for class in [
            "kanban-column",
            "kanban-card",
            "dragging",
            "drop-before",
            "drop-after",
            "drop-into",
            "drop-left",
            "drop-right",
        ] {
            assert!(CSS.contains(&format!(".{class}")), "{class} is not styled");
            assert!(
                board.contains(&format!("\"{class}\"")),
                "{class} is never used by the board"
            );
        }
    }

    #[test]
    fn the_stylesheet_uses_only_named_theme_colours_and_balanced_braces() {
        assert_eq!(CSS.matches('{').count(), CSS.matches('}').count());
        for name in CSS.split('@').skip(1) {
            let name: String = name
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            assert!(
                [
                    "theme_bg_color",
                    "theme_base_color",
                    "theme_fg_color",
                    "borders",
                    "theme_selected_bg_color"
                ]
                .contains(&name.as_str()),
                "unexpected colour name {name}"
            );
        }
    }
}
