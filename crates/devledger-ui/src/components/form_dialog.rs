use std::rc::Rc;

use gtk4 as gtk;
use gtk4::glib;
use gtk4::prelude::*;

/// The kind of input a form field offers.
#[derive(Debug, Clone)]
pub enum FieldKind {
    SingleLine,
    MultiLine,
    /// A drop-down of the given labels. The submitted value is the selected
    /// index (as text), because labels need not be unique.
    Choice(Vec<String>),
    /// A masked single-line field, for secrets such as access tokens.
    Password,
    /// A read-only explanatory line. It takes no input and submits an empty value.
    Hint,
}

/// One labelled input in a [`FormSpec`].
#[derive(Debug, Clone)]
pub struct FieldSpec {
    pub label: &'static str,
    pub kind: FieldKind,
    pub initial: String,
}

impl FieldSpec {
    #[must_use]
    pub fn single_line(label: &'static str, initial: impl Into<String>) -> Self {
        Self {
            label,
            kind: FieldKind::SingleLine,
            initial: initial.into(),
        }
    }

    #[must_use]
    pub fn multi_line(label: &'static str, initial: impl Into<String>) -> Self {
        Self {
            label,
            kind: FieldKind::MultiLine,
            initial: initial.into(),
        }
    }

    #[must_use]
    pub fn password(label: &'static str) -> Self {
        Self {
            label,
            kind: FieldKind::Password,
            initial: String::new(),
        }
    }

    /// Explanatory text shown in the form (the label is the text).
    #[must_use]
    pub fn hint(text: &'static str) -> Self {
        Self {
            label: text,
            kind: FieldKind::Hint,
            initial: String::new(),
        }
    }

    #[must_use]
    pub fn choice(label: &'static str, options: Vec<String>) -> Self {
        Self::choice_selected(label, options, 0)
    }

    /// A drop-down that starts on the option at index `selected`.
    #[must_use]
    pub fn choice_selected(label: &'static str, options: Vec<String>, selected: usize) -> Self {
        Self {
            label,
            kind: FieldKind::Choice(options),
            initial: selected.to_string(),
        }
    }
}

/// Describes a modal form.
#[derive(Debug, Clone)]
pub struct FormSpec {
    pub title: &'static str,
    pub submit_label: &'static str,
    pub fields: Vec<FieldSpec>,
}

/// Handle given to the submit callback to report the outcome.
///
/// The dialog stays open (and busy) until one of these is called, so slow
/// background work can finish and errors can be shown in context.
#[derive(Debug, Clone)]
pub struct Completion {
    window: gtk::Window,
    submit: gtk::Button,
    error: gtk::Label,
}

impl Completion {
    /// Closes the dialog.
    pub fn success(&self) {
        self.window.close();
    }

    /// Keeps the dialog open and shows `message`.
    pub fn failure(&self, message: &str) {
        self.error.set_text(message);
        self.error.set_visible(true);
        self.submit.set_sensitive(true);
    }
}

enum Input {
    Text(gtk::Entry),
    Area(gtk::TextView),
    Choice(gtk::DropDown),
    Password(gtk::PasswordEntry),
    Hint,
}

impl Input {
    fn value(&self) -> String {
        match self {
            Self::Text(entry) => entry.text().to_string(),
            Self::Area(view) => {
                let buffer = view.buffer();
                buffer
                    .text(&buffer.start_iter(), &buffer.end_iter(), false)
                    .to_string()
            }
            Self::Choice(drop_down) => drop_down.selected().to_string(),
            Self::Password(entry) => entry.text().to_string(),
            Self::Hint => String::new(),
        }
    }
}

/// Shows the form modally over `parent`.
///
/// `on_submit` receives one string per field, in order, and must eventually
/// call [`Completion::success`] or [`Completion::failure`].
pub fn present_form(
    parent: Option<&gtk::Window>,
    spec: &FormSpec,
    on_submit: impl Fn(Vec<String>, Completion) + 'static,
) {
    let window = gtk::Window::builder()
        .title(spec.title)
        .modal(true)
        .resizable(false)
        .default_width(440)
        .build();
    window.set_transient_for(parent);

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .margin_top(18)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();

    let submit = gtk::Button::builder()
        .label(spec.submit_label)
        .css_classes(["suggested-action"])
        .build();
    let cancel = gtk::Button::builder().label("Cancel").build();

    let inputs: Rc<Vec<Input>> = Rc::new(
        spec.fields
            .iter()
            .map(|field| append_field(&content, field))
            .collect(),
    );

    let error = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .visible(false)
        .css_classes(["error"])
        .build();
    content.append(&error);

    let buttons = gtk::Box::builder()
        .spacing(8)
        .halign(gtk::Align::End)
        .margin_top(6)
        .build();
    buttons.append(&cancel);
    buttons.append(&submit);
    content.append(&buttons);

    window.set_child(Some(&content));
    window.set_default_widget(Some(&submit));
    cancel.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| window.close()
    ));
    add_escape_to_close(&window);

    let completion = Completion {
        window: window.clone(),
        submit: submit.clone(),
        error,
    };
    submit.connect_clicked(move |button| {
        button.set_sensitive(false);
        completion.error.set_visible(false);
        let values = inputs.iter().map(Input::value).collect();
        on_submit(values, completion.clone());
    });

    window.present();
}

fn append_field(content: &gtk::Box, field: &FieldSpec) -> Input {
    if matches!(field.kind, FieldKind::Hint) {
        content.append(
            &gtk::Label::builder()
                .label(field.label)
                .xalign(0.0)
                .wrap(true)
                .max_width_chars(52)
                .css_classes(["dim-label"])
                .build(),
        );
        return Input::Hint;
    }
    let label = gtk::Label::builder().label(field.label).xalign(0.0).build();
    content.append(&label);

    match &field.kind {
        FieldKind::Password => {
            let entry = gtk::PasswordEntry::builder()
                .show_peek_icon(true)
                .activates_default(true)
                .hexpand(true)
                .build();
            entry.update_property(&[gtk::accessible::Property::Label(field.label)]);
            content.append(&entry);
            Input::Password(entry)
        }
        FieldKind::Hint => Input::Hint,
        FieldKind::SingleLine => {
            let entry = gtk::Entry::builder()
                .text(field.initial.as_str())
                .activates_default(true)
                .hexpand(true)
                .build();
            entry.update_property(&[gtk::accessible::Property::Label(field.label)]);
            content.append(&entry);
            Input::Text(entry)
        }
        FieldKind::MultiLine => {
            let view = gtk::TextView::builder()
                .wrap_mode(gtk::WrapMode::WordChar)
                .accepts_tab(false)
                .top_margin(6)
                .bottom_margin(6)
                .left_margin(6)
                .right_margin(6)
                .build();
            view.buffer().set_text(&field.initial);
            view.update_property(&[gtk::accessible::Property::Label(field.label)]);
            let scroller = gtk::ScrolledWindow::builder()
                .child(&view)
                .min_content_height(96)
                .has_frame(true)
                .build();
            content.append(&scroller);
            Input::Area(view)
        }
        FieldKind::Choice(options) => {
            let labels: Vec<&str> = options.iter().map(String::as_str).collect();
            let drop_down = gtk::DropDown::from_strings(&labels);
            // `initial` holds the starting index; anything else starts at 0.
            let start: u32 = field.initial.parse().unwrap_or(0);
            if usize::try_from(start).is_ok_and(|start| start < labels.len()) {
                drop_down.set_selected(start);
            }
            drop_down.update_property(&[gtk::accessible::Property::Label(field.label)]);
            content.append(&drop_down);
            Input::Choice(drop_down)
        }
    }
}

fn add_escape_to_close(window: &gtk::Window) {
    let controller = gtk::ShortcutController::new();
    let action = gtk::CallbackAction::new(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, _| {
            window.close();
            glib::Propagation::Stop
        }
    ));
    controller.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Escape"),
        Some(action),
    ));
    window.add_controller(controller);
}
