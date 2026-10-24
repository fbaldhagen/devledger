use gtk4 as gtk;
use gtk4::gdk;

/// Returns the first icon name the current icon theme provides, or the first
/// candidate if none is available (or there is no display to ask).
///
/// # Panics
///
/// Panics if `candidates` is empty.
#[must_use]
pub fn first_available<'a>(candidates: &[&'a str]) -> &'a str {
    let theme = gdk::Display::default().map(|display| gtk::IconTheme::for_display(&display));
    theme
        .and_then(|theme| candidates.iter().copied().find(|name| theme.has_icon(name)))
        .unwrap_or(candidates[0])
}
