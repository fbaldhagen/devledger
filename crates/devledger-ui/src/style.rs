//! The application's small stylesheet.
//!
//! It only uses the theme's own named colours, so cards and columns follow a
//! light or dark theme (and whatever accent the theme selects) instead of
//! carrying colours of their own.

/// Fixed accent hues. Text on a tinted chip is mixed towards the theme's own
/// text colour (see [`CHIP_TEXT_MIX`]), so one hue reads on light and dark.
pub const OK: (u8, u8, u8) = (0x2e, 0xc2, 0x7e);
pub const WARN: (u8, u8, u8) = (0xe5, 0xa5, 0x0a);
pub const BAD: (u8, u8, u8) = (0xe0, 0x1b, 0x24);

/// How far chip text is pulled from its hue towards the theme's text colour.
pub const CHIP_TEXT_MIX: f64 = 0.65;

/// Like [`CHIP_TEXT_MIX`] but for the red text of a Delete button, which sits
/// on a plain surface and must read at 4.5:1 even on darker themes.
pub const DESTRUCTIVE_TEXT_MIX: f64 = 0.74;

/// Opacity of the theme's text colour used for the outline of an empty tick
/// box. Strong enough to stand out from every surface (see the contrast test).
pub const CHECK_EDGE_ALPHA: f64 = 0.7;

fn hex((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The whole stylesheet.
///
/// Surfaces come from the theme (`theme_bg_color` is the canvas, `theme_base_color`
/// the raised surface, `theme_selected_bg_color` the accent), so a light or dark
/// theme, or a theme with another accent, carries through. Only three hues are
/// fixed: green, amber and red, used for meaning (live, needs attention, problem).
#[must_use]
pub fn css() -> String {
    format!("{}{RULES}{}", palette(), crate::board_colors::rules())
}

/// The colour definitions; the only part that is computed.
fn palette() -> String {
    let (ok, warn, bad) = (hex(OK), hex(WARN), hex(BAD));
    let mix = CHIP_TEXT_MIX;
    let edge = CHECK_EDGE_ALPHA;
    let destructive = DESTRUCTIVE_TEXT_MIX;
    format!(
        r"
@define-color dl_ok {ok};
@define-color dl_warn {warn};
@define-color dl_bad {bad};
@define-color dl_accent @theme_selected_bg_color;
@define-color dl_line alpha(@theme_fg_color, 0.16);
@define-color dl_line_soft alpha(@theme_fg_color, 0.09);
@define-color dl_ok_text mix(@dl_ok, @theme_fg_color, {mix});
@define-color dl_warn_text mix(@dl_warn, @theme_fg_color, {mix});
@define-color dl_bad_text mix(@dl_bad, @theme_fg_color, {mix});
@define-color dl_accent_text mix(@dl_accent, @theme_fg_color, {mix});
@define-color dl_check_edge alpha(@theme_fg_color, {edge});
@define-color dl_destructive_text mix(@dl_bad, @theme_fg_color, {destructive});
"
    )
}

const RULES: &str = r"
/* ---- type scale: our own, so it does not depend on the theme's classes ---- */
.dl-page-title { font-size: 1.7em; font-weight: 800; }
.dl-page-subtitle { opacity: 0.65; }
.dl-detail-title { font-size: 1.4em; font-weight: 800; }
.dl-card-title { font-size: 1.05em; font-weight: 700; }
.dl-section-title { font-size: 1.05em; font-weight: 700; }
.dl-meta { font-size: 0.85em; opacity: 0.65; }
.dl-field-label { font-size: 0.8em; font-weight: 700; opacity: 0.7; }

/* ---- canvas and panes ---- */
.dl-canvas { background: @theme_bg_color; }
.dl-list-pane {
    background: @theme_base_color;
    border-right: 1px solid @dl_line;
}
.dl-list-toolbar {
    padding: 8px 8px 8px 8px;
    background: shade(@theme_bg_color, 0.97);
    border-bottom: 1px solid @dl_line;
}
.dl-list-pane listview { background: transparent; }
.dl-list-pane listview > row {
    border-bottom: 1px solid @dl_line_soft;
    border-left: 3px solid transparent;
}
.dl-list-pane listview > row:hover { background: alpha(@theme_fg_color, 0.05); }
.dl-list-pane listview > row:selected {
    background: alpha(@dl_accent, 0.14);
    color: @theme_fg_color;
    border-left-color: @dl_accent;
}
.dl-list-pane listview > row:selected label.dim-label { opacity: 0.75; }
.dl-row-title { font-weight: 600; }

/* ---- sidebar ---- */
.dl-sidebar {
    background: shade(@theme_bg_color, 0.94);
    border-right: 1px solid @dl_line;
}
.dl-sidebar-top { padding: 8px 8px 6px 8px; }
.dl-sidebar list.navigation-sidebar { background: transparent; padding: 4px 0; }
.dl-sidebar list.navigation-sidebar > row {
    border-radius: 8px;
    margin: 1px 8px;
    padding: 0;
    border-left: 3px solid transparent;
}
.dl-sidebar list.navigation-sidebar > row:hover { background: alpha(@theme_fg_color, 0.07); }
.dl-sidebar list.navigation-sidebar > row:selected {
    background: alpha(@dl_accent, 0.18);
    color: @theme_fg_color;
    border-left-color: @dl_accent;
}
.dl-sidebar list.navigation-sidebar > row:selected label { font-weight: 700; }
.dl-sidebar list.navigation-sidebar > row:selected image { color: @dl_accent_text; opacity: 1; }
.dl-sidebar list.navigation-sidebar > row image { opacity: 0.7; }
.dl-sidebar button.dl-search {
    background: @theme_base_color;
    border: 1px solid @dl_line;
    border-radius: 8px;
    padding: 5px 8px;
    box-shadow: none;
}
.dl-sidebar button.dl-search:hover { border-color: @dl_accent; }
.dl-sidebar button.flat { min-width: 28px; }
.dl-nav-group {
    font-size: 0.72em;
    font-weight: 800;
    letter-spacing: 1px;
    opacity: 0.55;
    padding: 12px 18px 4px 18px;
}
.dl-nav-rule { margin: 8px 14px 4px 14px; opacity: 0.6; }

/* ---- cards ---- */
.dl-card {
    background: @theme_base_color;
    border: 1px solid @dl_line;
    border-radius: 10px;
    box-shadow: 0 1px 2px alpha(black, 0.07);
}
frame.dl-card { padding: 0; }
.dl-card-header {
    padding: 10px 14px;
    background: alpha(@theme_fg_color, 0.035);
    border-bottom: 1px solid @dl_line_soft;
    border-radius: 9px 9px 0 0;
}
.dl-card-body { padding: 4px 6px 8px 6px; }
.dl-source-live .dl-card-header { box-shadow: inset 4px 0 0 @dl_ok; }
.dl-source-stored .dl-card-header { box-shadow: inset 4px 0 0 @dl_accent; }
.dl-source-cached .dl-card-header { box-shadow: inset 4px 0 0 @dl_warn; }
.dl-source-problem .dl-card-header {
    box-shadow: inset 4px 0 0 @dl_bad;
    background: alpha(@dl_bad, 0.10);
}
.dl-card-body > button.flat,
.dl-card-body > button.dl-row {
    border-radius: 6px;
    margin: 1px 0;
}
.dl-card-body > button.flat:hover { background: alpha(@dl_accent, 0.09); }
.dl-divider { border-top: 1px solid @dl_line_soft; margin: 0 8px; }

frame.dl-bare { border: none; background: transparent; border-radius: 0 0 10px 10px; }
frame.dl-bare list { background: transparent; }
frame.dl-bare row { border-bottom: 1px solid @dl_line_soft; }
frame.dl-bare row:last-child { border-bottom: none; }
.dl-panel {
    background: @theme_base_color;
    border: 1px solid @dl_line;
    border-radius: 10px;
    padding: 14px 16px;
    box-shadow: 0 1px 2px alpha(black, 0.07);
}
.dl-panel .dl-section-title { font-size: 1.1em; }
flowboxchild { padding: 0; }
.dl-card-note { padding: 3px 10px; }
.dl-list-column { border-right: 1px solid @dl_line; background: @theme_base_color; }
.dl-list-column .dl-list-pane { border-right: none; }
label.error { color: @dl_bad_text; }
label.warning { color: @dl_warn_text; }
label.success { color: @dl_ok_text; }
separator.dl-rule { min-height: 1px; background: @dl_line_soft; }
.dl-stale .dl-card-header { background: alpha(@dl_warn, 0.14); }

/* attention rows carry a stripe for how urgent they are */
.dl-row { border-left: 4px solid transparent; }
.dl-row.sev-problem { border-left-color: @dl_bad; }
.dl-row.sev-attention { border-left-color: @dl_warn; }
.dl-row.sev-notice { border-left-color: alpha(@theme_fg_color, 0.30); }

/* ---- chips ---- */
.dl-chip {
    font-size: 0.8em;
    font-weight: 700;
    padding: 1px 9px;
    border-radius: 99px;
    background: alpha(@theme_fg_color, 0.09);
    color: alpha(@theme_fg_color, 0.8);
}
.dl-chip.chip-live { background: alpha(@dl_ok, 0.20); color: @dl_ok_text; }
.dl-chip.chip-stored { background: alpha(@dl_accent, 0.18); color: @dl_accent_text; }
.dl-chip.chip-cached { background: alpha(@dl_warn, 0.22); color: @dl_warn_text; }
.dl-chip.sev-problem { background: alpha(@dl_bad, 0.18); color: @dl_bad_text; }
.dl-chip.sev-attention { background: alpha(@dl_warn, 0.22); color: @dl_warn_text; }
.dl-chip.sev-notice { background: alpha(@theme_fg_color, 0.09); color: alpha(@theme_fg_color, 0.8); }

/* ---- summary tiles ---- */
.dl-tile {
    background: @theme_base_color;
    border: 1px solid @dl_line;
    border-radius: 10px;
    padding: 12px 16px;
    box-shadow: 0 1px 2px alpha(black, 0.07);
}
.dl-tile-value { font-size: 2em; font-weight: 800; }
.dl-tile-label { font-size: 0.8em; font-weight: 700; opacity: 0.65; }
.dl-tile.tone-good { border-top: 3px solid @dl_ok; }
.dl-tile.tone-warn { border-top: 3px solid @dl_warn; }
.dl-tile.tone-bad { border-top: 3px solid @dl_bad; }
.dl-tile.tone-info { border-top: 3px solid @dl_accent; }
.dl-tile.tone-pending { border-top: 3px solid alpha(@theme_fg_color, 0.25); }
.dl-tile.tone-good .dl-tile-value { color: @dl_ok_text; }
.dl-tile.tone-warn .dl-tile-value { color: @dl_warn_text; }
.dl-tile.tone-bad .dl-tile-value { color: @dl_bad_text; }
.dl-tile.tone-info .dl-tile-value { color: @dl_accent_text; }

/* ---- detail panes ---- */
.dl-detail-header {
    background: @theme_base_color;
    border-bottom: 1px solid @dl_line;
    padding: 14px 18px;
}
.dl-page { background: @theme_bg_color; }
.dl-paper {
    background: @theme_base_color;
    border: 1px solid @dl_line;
    border-radius: 10px;
    padding: 10px 14px;
}
scrolledwindow.dl-paper { padding: 6px; }
.dl-actionband {
    background: @theme_base_color;
    border-bottom: 1px solid @dl_line;
    padding: 8px 14px;
}
.dl-actionband separator { margin: 4px 4px; }
button.dl-destructive { color: @dl_destructive_text; }
button.dl-destructive:hover { background: alpha(@dl_bad, 0.14); }
button.dl-destructive:disabled { color: alpha(@theme_fg_color, 0.4); }

/* ---- the message strip at the top of the window ---- */
.dl-banner {
    padding: 6px 6px 6px 12px;
    border-bottom: 1px solid @dl_line;
}
.dl-banner.banner-error {
    background: alpha(@dl_bad, 0.12);
    box-shadow: inset 4px 0 0 @dl_bad;
}
.dl-banner.banner-info {
    background: alpha(@dl_accent, 0.12);
    box-shadow: inset 4px 0 0 @dl_accent;
}
.dl-banner.banner-error image { color: @dl_bad_text; }
.dl-banner.banner-info image { color: @dl_accent_text; }
.dl-actionbar {
    background: shade(@theme_bg_color, 0.97);
    border-top: 1px solid @dl_line;
    padding: 8px 14px;
}
.dl-toolbar {
    background: shade(@theme_bg_color, 0.97);
    border-bottom: 1px solid @dl_line;
    padding: 6px 10px;
}
.dl-subheader {
    font-weight: 700;
    padding: 6px 10px;
    background: alpha(@theme_fg_color, 0.04);
    border-bottom: 1px solid @dl_line_soft;
}

/* ---- tick boxes: an outlined box, filled with the text colour when ticked ----
   Built from the theme's text and surface colours only, so the box and its
   tick read on any theme (the accent is too pale on some, e.g. green on white). */
checkbutton check {
    min-width: 16px;
    min-height: 16px;
    border: 2px solid @dl_check_edge;
    border-radius: 5px;
    background-color: @theme_base_color;
    background-image: none;
    box-shadow: none;
    color: @theme_base_color;
}
checkbutton:hover check { border-color: @theme_fg_color; }
checkbutton check:checked,
checkbutton check:indeterminate {
    background-color: @theme_fg_color;
    border-color: @theme_fg_color;
    color: @theme_base_color;
}
checkbutton:disabled check { opacity: 0.45; }

/* ---- board ---- */
.kanban-column {
    background: shade(@theme_bg_color, 0.95);
    border: 1px solid @dl_line;
    border-radius: 10px;
}
.kanban-column .kanban-header {
    border-radius: 9px 9px 0 0;
    padding: 12px 6px 6px 10px;
}
.kanban-column .kanban-add { margin: 0 8px; }
.dl-swatch {
    min-width: 22px;
    min-height: 22px;
    padding: 0;
    border-radius: 11px;
    border: 2px solid alpha(@theme_fg_color, 0.3);
    background-image: none;
}
.dl-swatch.selected { border-color: @theme_fg_color; }
.dl-swatch.none {
    background: @theme_base_color;
    border: 2px dashed @dl_check_edge;
}
.dl-swatch.none.selected { border: 2px solid @theme_fg_color; }
.kanban-card {
    background: @theme_base_color;
    color: @theme_fg_color;
    border: 1px solid @dl_line;
    border-radius: 8px;
    padding: 8px 4px 8px 10px;
    box-shadow: 0 1px 2px alpha(black, 0.12);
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
    provider.load_from_string(&css());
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
    use super::{BAD, CHECK_EDGE_ALPHA, CHIP_TEXT_MIX, DESTRUCTIVE_TEXT_MIX, OK, WARN, css};
    use crate::theme::Rgb;

    /// Only classes that the board code actually adds may be styled, and
    /// every one it adds must be styled: a typo on either side is silent.
    #[test]
    fn the_stylesheet_and_the_board_agree_on_class_names() {
        let board = include_str!("views/board.rs");
        let css = css();
        for class in [
            "kanban-column",
            "kanban-card",
            "dragging",
            "drop-before",
            "drop-after",
            "drop-into",
            "drop-left",
            "drop-right",
            "kanban-header",
            "kanban-add",
        ] {
            assert!(css.contains(&format!(".{class}")), "{class} is not styled");
            assert!(
                board.contains(&format!("\"{class}\"")),
                "{class} is never used by the board"
            );
        }
    }

    /// Every `@name` the stylesheet reads is either a named colour the
    /// themes provide or one the stylesheet defines itself first.
    #[test]
    fn the_stylesheet_uses_only_known_colour_names_and_balanced_braces() {
        let css = css();
        assert_eq!(css.matches('{').count(), css.matches('}').count());
        let defined: Vec<String> = css
            .lines()
            .filter_map(|line| line.strip_prefix("@define-color "))
            .map(|rest| rest.split_whitespace().next().unwrap_or("").to_owned())
            .collect();
        for name in css.split('@').skip(1) {
            let name: String = name
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if name == "define" {
                continue;
            }
            assert!(
                [
                    "theme_bg_color",
                    "theme_base_color",
                    "theme_fg_color",
                    "theme_selected_bg_color"
                ]
                .contains(&name.as_str())
                    || defined.contains(&name),
                "unexpected colour name {name}"
            );
        }
        // A colour must be defined before another definition uses it.
        for (index, line) in css.lines().enumerate() {
            let Some(rest) = line.strip_prefix("@define-color ") else {
                continue;
            };
            let (name, value) = rest.split_once(' ').unwrap_or((rest, ""));
            for used in value.split('@').skip(1) {
                let used: String = used
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if used.starts_with("dl_") {
                    let earlier = css
                        .lines()
                        .take(index)
                        .any(|l| l.starts_with(&format!("@define-color {used} ")));
                    assert!(earlier, "{name} uses {used} before it is defined");
                }
            }
        }
    }

    /// Every class the shared widgets add must be styled, so a renamed class
    /// cannot silently lose its look.
    #[test]
    fn every_class_the_widgets_use_is_styled() {
        let css = css();
        for class in crate::components::card::STYLED_CLASSES {
            assert!(css.contains(&format!(".{class}")), "{class} is not styled");
        }
    }

    // ---- contrast of the tinted chips, worked out the way GTK does ----

    fn channel(c: u8) -> f64 {
        f64::from(c) / 255.0
    }
    fn mix(a: Rgb, b: Rgb, amount: f64) -> Rgb {
        let m = |x: f64, y: f64| x * (1.0 - amount) + y * amount;
        Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
    }
    fn over(top: Rgb, alpha: f64, below: Rgb) -> Rgb {
        mix(below, top, alpha)
    }
    fn luminance(c: Rgb) -> f64 {
        let lin = |v: f64| {
            if v <= 0.039_28 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.0) + 0.7152 * lin(c.1) + 0.0722 * lin(c.2)
    }
    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let (la, lb) = (luminance(a), luminance(b));
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    /// Adwaita's light and dark text and raised-surface colours.
    const LIGHT: (Rgb, Rgb) = (Rgb(0.180, 0.204, 0.212), Rgb(1.0, 1.0, 1.0));
    const DARK: (Rgb, Rgb) = (Rgb(1.0, 1.0, 1.0), Rgb(0.141, 0.141, 0.141));

    #[test]
    fn chip_text_is_readable_on_its_tint_in_light_and_dark_themes() {
        for (name, hue, tint) in [("ok", OK, 0.20), ("warn", WARN, 0.22), ("bad", BAD, 0.18)] {
            let hue = Rgb(channel(hue.0), channel(hue.1), channel(hue.2));
            for (theme, (fg, base)) in [("light", LIGHT), ("dark", DARK)] {
                let text = mix(hue, fg, CHIP_TEXT_MIX);
                let background = over(hue, tint, base);
                let ratio = contrast(text, background);
                assert!(ratio >= 4.5, "{name} chip on {theme}: contrast {ratio:.2}");
            }
        }
    }

    // ---- the message strip ----

    /// Text sits in the theme's own colour on a 12 % tint of the strip's hue
    /// over the canvas; the icon (the hue pulled towards the text colour) must
    /// stand out as a graphic. Accents of any lightness are tried, since the
    /// theme picks the accent.
    #[test]
    fn banner_text_and_icon_are_readable_on_their_tint() {
        const TINT: f64 = 0.12;
        let bad = Rgb(channel(BAD.0), channel(BAD.1), channel(BAD.2));
        let accents = [
            Rgb(0.0, 0.0, 0.0),
            Rgb(1.0, 1.0, 1.0),
            Rgb(0.5, 0.5, 0.5),
            Rgb(0.21, 0.52, 0.89),
            Rgb(0.56, 0.74, 0.42),
        ];
        for (name, fg, _, canvas) in THEMES {
            let hues = std::iter::once(("error", bad)).chain(accents.iter().map(|a| ("info", *a)));
            for (kind, hue) in hues {
                let background = over(hue, TINT, canvas);
                let text = contrast(fg, background);
                assert!(text >= 4.5, "{name} {kind} banner text: {text:.2}");
                let icon = contrast(mix(hue, fg, CHIP_TEXT_MIX), background);
                assert!(icon >= 3.0, "{name} {kind} banner icon: {icon:.2}");
            }
        }
    }

    /// The red text of a Delete button must read on the raised band, and on
    /// its own hover tint.
    #[test]
    fn the_delete_button_text_is_readable_at_rest_and_on_hover() {
        let bad = Rgb(channel(BAD.0), channel(BAD.1), channel(BAD.2));
        for (name, fg, base, _) in THEMES {
            let text = mix(bad, fg, DESTRUCTIVE_TEXT_MIX);
            let rest = contrast(text, base);
            let hover = contrast(text, over(bad, 0.14, base));
            assert!(rest >= 4.5, "{name}: at rest {rest:.2}");
            assert!(hover >= 4.5, "{name}: on hover {hover:.2}");
        }
    }

    // ---- column colours ----

    /// A column's background is the canvas darkened by 5 % (`shade(..., 0.95)`).
    fn column_background(canvas: Rgb) -> Rgb {
        mix(canvas, Rgb(0.0, 0.0, 0.0), 0.05)
    }

    fn hue_rgb(color: devledger_domain::kanban::ColumnColor) -> Rgb {
        let (r, g, b) = crate::board_colors::hue(color);
        Rgb(channel(r), channel(g), channel(b))
    }

    /// The column title is the theme's text colour on the header tint, which
    /// is a fixed hue over the column background: it must stay readable for
    /// every colour on every theme.
    #[test]
    fn column_titles_are_readable_on_every_colour_tint() {
        for (name, fg, _, canvas) in THEMES {
            for color in devledger_domain::kanban::ColumnColor::ALL {
                let tint = over(
                    hue_rgb(color),
                    crate::board_colors::HEADER_TINT,
                    column_background(canvas),
                );
                let ratio = contrast(fg, tint);
                assert!(ratio >= 4.5, "{name} {color:?}: {ratio:.2}");
            }
        }
    }

    /// The coloured edge must show against the column on light and dark
    /// themes alike (it is a cue, not the only one: the name is the label).
    #[test]
    fn the_coloured_edge_shows_against_the_column_on_every_theme() {
        for (name, _, _, canvas) in THEMES {
            for color in devledger_domain::kanban::ColumnColor::ALL {
                let ratio = contrast(hue_rgb(color), column_background(canvas));
                assert!(ratio >= 2.2, "{name} {color:?}: {ratio:.2}");
            }
        }
    }

    /// A menu swatch must show against the popover's surface. Mid-tone hues
    /// cannot reach 3:1 on both a white and a dark surface, so the swatch also
    /// has an outline ring (`.dl-swatch`) and a name (tooltip, accessible label);
    /// the fill itself must still reach 2.2:1.
    #[test]
    fn colour_swatches_stand_out_on_the_popover_surface() {
        for (name, _, base, _) in THEMES {
            for color in devledger_domain::kanban::ColumnColor::ALL {
                let ratio = contrast(hue_rgb(color), base);
                assert!(ratio >= 2.2, "{name} {color:?}: {ratio:.2}");
            }
        }
    }

    /// No two colours may be confused: every pair differs enough in hue
    /// channel terms to be told apart (a coarse guard against a copy-paste).
    #[test]
    fn no_two_column_colours_are_near_identical() {
        let all = devledger_domain::kanban::ColumnColor::ALL;
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                let (x, y) = (hue_rgb(*a), hue_rgb(*b));
                let distance = (x.0 - y.0).abs() + (x.1 - y.1).abs() + (x.2 - y.2).abs();
                assert!(
                    distance > 0.35,
                    "{a:?} and {b:?} are too alike: {distance:.2}"
                );
            }
        }
    }

    // ---- tick boxes ----

    /// Text colour, raised surface and canvas of a few themes: Adwaita light
    /// and dark, and rough stand-ins for Mint-Y (light) and Mint-Y-Dark, whose
    /// exact values were not measured; the rules only need the text/surface pair.
    const THEMES: [(&str, Rgb, Rgb, Rgb); 4] = [
        (
            "Adwaita",
            Rgb(0.180, 0.204, 0.212),
            Rgb(1.0, 1.0, 1.0),
            Rgb(0.965, 0.961, 0.957),
        ),
        (
            "Adwaita dark",
            Rgb(1.0, 1.0, 1.0),
            Rgb(0.141, 0.141, 0.141),
            Rgb(0.208, 0.208, 0.208),
        ),
        (
            "Mint-Y-like",
            Rgb(0.24, 0.24, 0.24),
            Rgb(1.0, 1.0, 1.0),
            Rgb(0.91, 0.91, 0.91),
        ),
        (
            "Mint-Y-Dark-like",
            Rgb(0.85, 0.85, 0.85),
            Rgb(0.25, 0.25, 0.25),
            Rgb(0.21, 0.21, 0.21),
        ),
    ];

    /// The outline of an empty box must be at least 3:1 against every surface
    /// it can sit on (WCAG 1.4.11): the raised surface of a card, the canvas
    /// and the slightly darker sidebar/band tints.
    #[test]
    fn an_empty_tick_box_outline_stands_out_from_every_surface() {
        for (name, fg, base, canvas) in THEMES {
            let darker = |c: Rgb, k: f64| Rgb(c.0 * k, c.1 * k, c.2 * k);
            for (surface_name, surface) in [
                ("raised", base),
                ("canvas", canvas),
                ("band", darker(canvas, 0.97)),
                ("sidebar", darker(canvas, 0.94)),
            ] {
                // The box is filled with the raised colour, the outline sits on the surface.
                let edge = over(fg, CHECK_EDGE_ALPHA, surface);
                let outline_vs_surface = contrast(edge, surface);
                assert!(
                    outline_vs_surface >= 3.0,
                    "{name} on {surface_name}: outline contrast {outline_vs_surface:.2}"
                );
                let outline_vs_inside = contrast(edge, base);
                assert!(
                    outline_vs_inside >= 3.0,
                    "{name} on {surface_name}: outline against the box {outline_vs_inside:.2}"
                );
            }
        }
    }

    /// A ticked box is the text colour with the tick in the surface colour, so
    /// the tick reads like text and the state is unmistakable at a glance.
    #[test]
    fn a_ticked_box_differs_clearly_from_an_empty_one() {
        for (name, fg, base, _) in THEMES {
            let tick_on_fill = contrast(base, fg);
            assert!(
                tick_on_fill >= 4.5,
                "{name}: tick on fill {tick_on_fill:.2}"
            );
            let fill_vs_empty = contrast(fg, base);
            assert!(
                fill_vs_empty >= 4.5,
                "{name}: ticked vs empty {fill_vs_empty:.2}"
            );
        }
    }

    /// The rules exist for the ticked, empty, hover and disabled states, hide
    /// the theme's gradient, and read the edge colour the palette defines.
    #[test]
    fn the_stylesheet_styles_every_state_of_a_tick_box() {
        let css = css();
        for needle in [
            "checkbutton check {",
            "checkbutton check:checked",
            "checkbutton check:indeterminate",
            "checkbutton:hover check",
            "checkbutton:disabled check",
            "background-image: none;",
            "border: 2px solid @dl_check_edge;",
        ] {
            assert!(css.contains(needle), "missing: {needle}");
        }
        assert!(css.contains(&format!(
            "@define-color dl_check_edge alpha(@theme_fg_color, {CHECK_EDGE_ALPHA});"
        )));
    }

    /// Every tick box is a plain `CheckButton`, which the rules above style
    /// globally. A custom one drawn another way would escape them, so the
    /// views that exist today are listed: a new one must be added here on purpose.
    #[test]
    fn the_views_that_use_a_tick_box_are_the_known_ones() {
        let sources = [
            (
                "views/next_actions.rs",
                include_str!("views/next_actions.rs"),
            ),
            ("views/settings.rs", include_str!("views/settings.rs")),
            ("views/board.rs", include_str!("views/board.rs")),
            ("views/journal.rs", include_str!("views/journal.rs")),
            ("views/decisions.rs", include_str!("views/decisions.rs")),
            ("views/projects.rs", include_str!("views/projects.rs")),
            (
                "views/repositories.rs",
                include_str!("views/repositories.rs"),
            ),
            ("views/overview.rs", include_str!("views/overview.rs")),
            ("views/commit_menu.rs", include_str!("views/commit_menu.rs")),
        ];
        let with: Vec<&str> = sources
            .iter()
            .filter(|(_, text)| text.contains("CheckButton"))
            .map(|(name, _)| *name)
            .collect();
        assert_eq!(
            with,
            [
                "views/next_actions.rs",
                "views/settings.rs",
                "views/commit_menu.rs"
            ]
        );
    }
}
