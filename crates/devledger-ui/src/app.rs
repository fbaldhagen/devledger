use gtk4::prelude::*;
use std::process::ExitCode;

use devledger_application::AppServices;
use gtk4::{Application, ApplicationWindow, Label, gio};
use tokio::runtime::Handle;

use crate::bridge::BackgroundRunner;

/// Reverse-DNS application identifier. Replace with an identifier under a
/// domain the project controls before the first public release.
pub const APPLICATION_ID: &str = "org.devledger.DevLedger";

const DEFAULT_WINDOW_SIZE: (i32, i32) = (1280, 800);

/// Builds the GTK application and runs its main loop until the user quits.
#[must_use]
pub fn run(runtime: Handle, services: AppServices) -> ExitCode {
    let application = Application::builder()
        .application_id(APPLICATION_ID)
        .build();

    let runner = BackgroundRunner::new(runtime);
    application.connect_startup(register_actions);
    application.connect_activate(move |app| present_main_window(app, &runner, &services));

    // Arguments are handled by the binary, not forwarded to GTK.
    let code = application.run_with_args::<&str>(&[]);
    u8::try_from(code.value()).map_or(ExitCode::FAILURE, ExitCode::from)
}

fn register_actions(app: &Application) {
    let quit = gio::ActionEntry::builder("quit")
        .activate(|app: &Application, _, _| app.quit())
        .build();
    app.add_action_entries([quit]);
    app.set_accels_for_action("app.quit", &["<Control>q"]);
}

fn present_main_window(app: &Application, _runner: &BackgroundRunner, _services: &AppServices) {
    if let Some(window) = app.active_window() {
        window.present();
        return;
    }

    let placeholder = Label::builder()
        .label("DevLedger")
        .css_classes(["title-1"])
        .hexpand(true)
        .vexpand(true)
        .build();

    ApplicationWindow::builder()
        .application(app)
        .title("DevLedger")
        .default_width(DEFAULT_WINDOW_SIZE.0)
        .default_height(DEFAULT_WINDOW_SIZE.1)
        .child(&placeholder)
        .build()
        .present();
}
