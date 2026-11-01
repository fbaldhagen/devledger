//! Colours for the commit graph and reference labels.
//!
//! Mid-lightness, moderately saturated colours stay readable on both light
//! and dark backgrounds. They are the GNOME palette's blue, orange, green,
//! purple, yellow plus a teal, a pink and a slate.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgb(pub f64, pub f64, pub f64);

pub const LANE_COLORS: [Rgb; 8] = [
    Rgb(0.208, 0.518, 0.894), // blue
    Rgb(0.902, 0.380, 0.000), // orange
    Rgb(0.180, 0.761, 0.494), // green
    Rgb(0.753, 0.380, 0.796), // purple
    Rgb(0.898, 0.647, 0.039), // amber
    Rgb(0.102, 0.624, 0.710), // teal
    Rgb(0.827, 0.314, 0.478), // pink
    Rgb(0.490, 0.541, 0.588), // slate
];

/// Lane colour for a layout colour index.
#[must_use]
pub fn lane_color(index: u16) -> Rgb {
    LANE_COLORS[usize::from(index) % LANE_COLORS.len()]
}

pub const LOCAL_BRANCH: Rgb = Rgb(0.180, 0.761, 0.494);
pub const REMOTE_BRANCH: Rgb = Rgb(0.208, 0.518, 0.894);
pub const TAG: Rgb = Rgb(0.898, 0.647, 0.039);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_wrap_around_the_palette() {
        assert_eq!(lane_color(0), lane_color(8));
        assert_eq!(lane_color(3), lane_color(65_535 - (65_535 % 8) + 3));
        assert_ne!(lane_color(0), lane_color(1));
    }

    #[test]
    fn all_lane_colours_are_distinct_and_in_range() {
        for (i, a) in LANE_COLORS.iter().enumerate() {
            assert!([a.0, a.1, a.2].iter().all(|c| (0.0..=1.0).contains(c)));
            for b in &LANE_COLORS[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }
}
