use std::rc::Rc;

use gtk4 as gtk;
use gtk4::prelude::*;

/// Label and handler of the optional button on a status page.
pub type PageAction<'a> = (&'a str, Rc<dyn Fn()>);

/// A centred icon, title and description, with an optional action button.
///
/// Used for empty, loading-failed and "coming soon" states.
pub fn status_page(
    icon_name: &str,
    title: &str,
    description: &str,
    action: Option<PageAction<'_>>,
) -> gtk::Box {
    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .build();

    page.append(
        &gtk::Image::builder()
            .icon_name(icon_name)
            .pixel_size(64)
            .css_classes(["dim-label"])
            .build(),
    );
    page.append(
        &gtk::Label::builder()
            .label(title)
            .css_classes(["title-2"])
            .build(),
    );
    page.append(
        &gtk::Label::builder()
            .label(description)
            .wrap(true)
            .justify(gtk::Justification::Center)
            .max_width_chars(52)
            .css_classes(["dim-label"])
            .build(),
    );

    if let Some((label, on_click)) = action {
        let button = gtk::Button::builder()
            .label(label)
            .halign(gtk::Align::Center)
            .build();
        button.connect_clicked(move |_| on_click());
        page.append(&button);
    }
    page
}
