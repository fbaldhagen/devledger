use std::process::ExitCode;

use devledger_application::AppServices;
use gtk4::prelude::*;
use gtk4::{Application, gio};
use tokio::runtime::Handle;

use crate::bridge::BackgroundRunner;
use crate::window;

/// Reverse-DNS application identifier, under a domain the author controls.
///
/// It is also the name of the desktop entry, the `AppStream` component and the
/// icon in `packaging/`; a test in the binary crate keeps them in step. The
/// data directories are named after the program, not this identifier, so
/// changing it never moves anyone's database.
pub const APPLICATION_ID: &str = "dev.fbaldhagen.DevLedger";

/// Builds the GTK application and runs its main loop until the user quits.
#[must_use]
pub fn run(runtime: Handle, services: AppServices) -> ExitCode {
    // Lets the window manager match the window to its desktop entry (the
    // entry's StartupWMClass). This is GLib only, so it may run before GTK starts.
    gtk4::glib::set_prgname(Some(APPLICATION_ID));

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
    // GTK must be initialised first, which `Application::run` has done by the
    // time it emits `startup`. The icon theme supplies the picture by name.
    gtk4::Window::set_default_icon_name(APPLICATION_ID);
    crate::style::install();

    let quit = gio::ActionEntry::builder("quit")
        .activate(|app: &Application, _, _| app.quit())
        .build();
    app.add_action_entries([quit]);
    app.set_accels_for_action("app.quit", &["<Control>q"]);
}

fn present_main_window(app: &Application, runner: &BackgroundRunner, services: &AppServices) {
    // A second activation (for example launching the app again) raises the window.
    if let Some(existing) = app.active_window() {
        existing.present();
        return;
    }
    window::build(app, runner, services).present();
}
