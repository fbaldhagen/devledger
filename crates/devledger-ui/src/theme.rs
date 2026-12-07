//! Colour choices that depend on whether the host theme is light or dark.
//!
//! Pure functions only, so the contrast rules can be unit-tested without a
//! display. Widgets ask [`is_dark`] with their own foreground colour: a theme
//! whose text is light is a dark theme.

/// An opaque colour, each channel 0.0 to 1.0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb(pub f64, pub f64, pub f64);

/// Link colour on a light background (Adwaita's darkest blue).
pub const LINK_ON_LIGHT: Rgb = Rgb(0.102, 0.373, 0.706); // #1a5fb4
/// Link colour on a dark background (Adwaita's lighter blue).
pub const LINK_ON_DARK: Rgb = Rgb(0.471, 0.682, 0.929); // #78aeed

/// True when text drawn in `foreground` is light, i.e. the theme is dark.
#[must_use]
pub fn is_dark(foreground: Rgb) -> bool {
    // Same split the graph uses: perceived brightness of the text colour.
    0.2126 * foreground.0 + 0.7152 * foreground.1 + 0.0722 * foreground.2 > 0.5
}

/// Opacity of the normal text colour used for quoted text: softer than body
/// text but still clearly readable on light and dark themes.
pub const QUOTE_ALPHA: f64 = 0.75;

/// The link colour that stays readable for text of `foreground` colour.
#[must_use]
pub fn link_color(foreground: Rgb) -> Rgb {
    if is_dark(foreground) {
        LINK_ON_DARK
    } else {
        LINK_ON_LIGHT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG relative luminance.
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

    /// WCAG contrast ratio, 1.0 (none) to 21.0 (black on white).
    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let (la, lb) = (luminance(a), luminance(b));
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    const WHITE: Rgb = Rgb(1.0, 1.0, 1.0);
    const NEAR_BLACK: Rgb = Rgb(0.1, 0.1, 0.1);

    #[test]
    fn contrast_has_the_known_extremes() {
        assert!((contrast(WHITE, Rgb(0.0, 0.0, 0.0)) - 21.0).abs() < 1e-9);
        assert!((contrast(WHITE, WHITE) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn light_text_means_a_dark_theme_and_dark_text_a_light_one() {
        assert!(is_dark(WHITE));
        assert!(!is_dark(NEAR_BLACK));
        // Typical dark-theme text is light grey, not pure white.
        assert!(is_dark(Rgb(0.8, 0.8, 0.8)));
        assert!(!is_dark(Rgb(0.3, 0.3, 0.3)));
    }

    #[test]
    fn links_are_readable_on_common_light_backgrounds() {
        for base in [WHITE, Rgb(0.96, 0.96, 0.96)] {
            let c = contrast(link_color(NEAR_BLACK), base);
            assert!(c >= 4.5, "contrast {c} on {base:?}");
        }
    }

    #[test]
    fn links_are_readable_on_common_dark_backgrounds() {
        // Adwaita dark text view, Adwaita dark window, a lighter dark theme.
        for base in [
            Rgb(0.118, 0.118, 0.118),
            Rgb(0.141, 0.141, 0.141),
            Rgb(0.2, 0.2, 0.2),
        ] {
            let c = contrast(link_color(WHITE), base);
            assert!(c >= 4.5, "contrast {c} on {base:?}");
        }
    }

    fn blend(fg: Rgb, bg: Rgb, a: f64) -> Rgb {
        Rgb(
            fg.0 * a + bg.0 * (1.0 - a),
            fg.1 * a + bg.1 * (1.0 - a),
            fg.2 * a + bg.2 * (1.0 - a),
        )
    }

    #[test]
    fn quoted_text_stays_readable_on_light_and_dark() {
        let dark_base = Rgb(0.176, 0.176, 0.176);
        let c = contrast(blend(WHITE, dark_base, QUOTE_ALPHA), dark_base);
        assert!(c >= 4.5, "dark: {c}");
        let c = contrast(blend(NEAR_BLACK, WHITE, QUOTE_ALPHA), WHITE);
        assert!(c >= 4.5, "light: {c}");
        // The old fixed mid-grey failed on dark.
        assert!(contrast(Rgb(0.5, 0.5, 0.5), dark_base) < 4.5);
    }

    #[test]
    fn the_old_fixed_blue_was_too_faint_on_dark_which_is_why_it_is_gone() {
        let old = Rgb(0.208, 0.518, 0.894); // #3584e4
        assert!(contrast(old, Rgb(0.141, 0.141, 0.141)) < 4.5);
    }
}
