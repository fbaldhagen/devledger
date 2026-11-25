//! The "GitHub" part of Settings: who is signed in, and how to sign in or out.

use std::cell::Cell;
use std::rc::Rc;

use devledger_application::cancel::CancelToken;
use devledger_application::github::{AccountState, AccountStatus, DeviceChallenge};
use devledger_application::ports::StorageKind;
use devledger_application::preferences::GITHUB_REFRESH_CHOICES;
use gtk4 as gtk;
use gtk4::prelude::*;
use gtk4::{gio, glib};

use super::{heading, parent_window};
use crate::components::{FieldSpec, FormSpec, present_form};
use crate::context::UiContext;
use crate::errors::user_message;
use crate::remote::RemoteRefreshController;

/// The wording of one automatic-refresh choice.
#[must_use]
pub fn interval_label(minutes: u32) -> String {
    match minutes {
        0 => "Never (only when I ask)".to_owned(),
        60 => "Every hour".to_owned(),
        m if m % 60 == 0 => format!("Every {} hours", m / 60),
        m => format!("Every {m} minutes"),
    }
}

/// Where `minutes` sits in the list of choices (the first, "never", if it is
/// not one of them).
#[must_use]
pub fn interval_index(minutes: u32) -> u32 {
    GITHUB_REFRESH_CHOICES
        .iter()
        .position(|choice| *choice == minutes)
        .and_then(|index| u32::try_from(index).ok())
        .unwrap_or(0)
}

/// What to show for an account status (pure, so it can be unit-tested).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountText {
    pub headline: String,
    pub storage_note: &'static str,
    /// Explains why "Sign in with GitHub" is unavailable, if it is.
    pub device_hint: Option<&'static str>,
    pub signed_in: bool,
}

#[must_use]
pub fn account_text(status: &AccountStatus) -> AccountText {
    let (headline, signed_in) = match &status.state {
        AccountState::SignedIn { login } => (format!("Signed in as {login}"), true),
        AccountState::SignedOut => ("Not signed in".to_owned(), false),
    };
    let storage_note = match status.storage {
        StorageKind::Keyring => "Your access token is kept in the system keyring.",
        StorageKind::SessionOnly => {
            "No system keyring was found, so your access token is kept in memory only and is \
             forgotten when DevLedger closes."
        }
    };
    let device_hint = (!signed_in && !status.device_flow_available).then_some(
        "Signing in with a code isn’t set up in this build. You can sign in with an access token.",
    );
    AccountText {
        headline,
        storage_note,
        device_hint,
        signed_in,
    }
}

pub struct GitHubSection {
    root: gtk::Box,
    inner: Rc<Inner>,
}

struct Inner {
    ctx: UiContext,
    refresh: RemoteRefreshController,
    interval: gtk::DropDown,
    /// Set while code (not the person) changes the interval menu.
    updating_interval: Cell<bool>,
    root: gtk::Box,
    headline: gtk::Label,
    storage: gtk::Label,
    hint: gtk::Label,
    sign_in: gtk::Button,
    token: gtk::Button,
    sign_out: gtk::Button,
}

impl GitHubSection {
    pub fn new(ctx: &UiContext, refresh: &RemoteRefreshController) -> Self {
        let headline = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["title-4"])
            .build();
        let note = |css: &[&str]| {
            gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .css_classes(css)
                .build()
        };
        let storage = note(&["dim-label"]);
        let hint = note(&["dim-label"]);
        let sign_in = gtk::Button::builder()
            .label("Sign in with GitHub…")
            .css_classes(["suggested-action"])
            .build();
        let token = gtk::Button::with_label("Use Access Token…");
        let sign_out = gtk::Button::with_label("Sign Out");

        let buttons = gtk::Box::builder().spacing(8).build();
        buttons.append(&sign_in);
        buttons.append(&token);
        buttons.append(&sign_out);

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .build();
        root.append(&heading("GitHub"));
        root.append(&headline);
        root.append(&storage);
        root.append(&hint);
        root.append(&buttons);

        let labels: Vec<String> = GITHUB_REFRESH_CHOICES
            .iter()
            .map(|minutes| interval_label(*minutes))
            .collect();
        let interval =
            gtk::DropDown::from_strings(&labels.iter().map(String::as_str).collect::<Vec<_>>());
        interval.update_property(&[gtk::accessible::Property::Label(
            "Refresh GitHub repositories automatically",
        )]);
        let interval_row = gtk::Box::builder().spacing(8).margin_top(8).build();
        interval_row.append(
            &gtk::Label::builder()
                .label("Refresh the repository list automatically:")
                .xalign(0.0)
                .build(),
        );
        interval_row.append(&interval);
        root.append(&interval_row);
        root.append(
            &gtk::Label::builder()
                .label(
                    "Off by default. A refresh only reads your repository list from GitHub; it \
                     never changes anything there or in your local repositories. You can always \
                     refresh by hand from the Repositories list.",
                )
                .xalign(0.0)
                .wrap(true)
                .css_classes(["dim-label"])
                .build(),
        );

        let inner = Rc::new(Inner {
            ctx: ctx.clone(),
            refresh: refresh.clone(),
            interval,
            updating_interval: Cell::new(false),
            root: root.clone(),
            headline,
            storage,
            hint,
            sign_in,
            token,
            sign_out,
        });
        Inner::wire(&inner);
        Self { root, inner }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    pub fn reload(&self) {
        self.inner.reload();
    }
}

impl Inner {
    fn wire(this: &Rc<Self>) {
        this.sign_in.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.start_device_sign_in()
        });
        this.token.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.ask_for_token()
        });
        this.sign_out.connect_clicked({
            let this = Rc::clone(this);
            move |_| this.confirm_sign_out()
        });
        this.interval.connect_selected_notify({
            let this = Rc::clone(this);
            move |dropdown| {
                if !this.updating_interval.get() {
                    this.choose_interval(dropdown.selected());
                }
            }
        });
    }

    /// Remembers the chosen interval and applies it straight away.
    fn choose_interval(self: &Rc<Self>, index: u32) {
        let Some(minutes) = usize::try_from(index)
            .ok()
            .and_then(|index| GITHUB_REFRESH_CHOICES.get(index))
            .copied()
        else {
            return;
        };
        let this = Rc::clone(self);
        self.ctx.call(
            move |services| services.preferences.set_github_refresh_minutes(minutes),
            move |result| match result {
                Ok(()) => this.refresh.set_interval_minutes(minutes),
                Err(error) => this.ctx.banner().show_error(&user_message(&error)),
            },
        );
    }

    fn show_interval(self: &Rc<Self>) {
        let this = Rc::clone(self);
        self.ctx.call(
            |services| services.preferences.load(),
            move |result| {
                if let Ok(preferences) = result {
                    this.updating_interval.set(true);
                    this.interval
                        .set_selected(interval_index(preferences.github_refresh_minutes));
                    this.updating_interval.set(false);
                }
            },
        );
    }

    fn reload(self: &Rc<Self>) {
        self.show_interval();
        let this = Rc::clone(self);
        self.ctx.call(
            |services| services.github.status(),
            move |result| match result {
                Ok(status) => this.apply(&status),
                Err(error) => this.ctx.banner().show_error(&user_message(&error)),
            },
        );
    }

    fn apply(&self, status: &AccountStatus) {
        let text = account_text(status);
        self.headline.set_text(&text.headline);
        self.storage.set_text(text.storage_note);
        self.hint.set_text(text.device_hint.unwrap_or_default());
        self.hint.set_visible(text.device_hint.is_some());

        self.sign_in.set_visible(!text.signed_in);
        self.sign_in.set_sensitive(status.device_flow_available);
        self.token.set_visible(!text.signed_in);
        self.sign_out.set_visible(text.signed_in);
    }

    // ---------------------------------------------------- device flow

    fn start_device_sign_in(self: &Rc<Self>) {
        self.sign_in.set_sensitive(false);
        let this = Rc::clone(self);
        self.ctx.run(
            |services| async move { services.github.begin_device_sign_in().await },
            move |result| {
                this.sign_in.set_sensitive(true);
                match result {
                    Ok(challenge) => this.wait_for_authorisation(challenge),
                    Err(error) => this.ctx.banner().show_error(&user_message(&error)),
                }
            },
        );
    }

    fn wait_for_authorisation(self: &Rc<Self>, challenge: DeviceChallenge) {
        let cancel = CancelToken::new();
        let dialog = DeviceDialog::present(parent_window(&self.root).as_ref(), &challenge, {
            let cancel = cancel.clone();
            move || cancel.cancel()
        });

        let this = Rc::clone(self);
        self.ctx.run(
            move |services| async move {
                services
                    .github
                    .finish_device_sign_in(&challenge, &cancel)
                    .await
            },
            move |result| {
                // The person closed the dialog: nothing more to say.
                if dialog.closed.get() {
                    return;
                }
                dialog.window.close();
                match result {
                    Ok(account) => {
                        this.ctx
                            .banner()
                            .show_info(&format!("Signed in to GitHub as {}.", account.login));
                        this.reload();
                    }
                    Err(error) => this.ctx.banner().show_error(&user_message(&error)),
                }
            },
        );
    }

    // ------------------------------------------------------ token

    fn ask_for_token(self: &Rc<Self>) {
        let spec = FormSpec {
            title: "Sign in with an Access Token",
            submit_label: "Sign In",
            fields: vec![
                FieldSpec::hint(
                    "Create a fine-grained personal access token on GitHub (Settings, Developer \
                     settings) with read-only access. DevLedger only reads your repositories.",
                ),
                FieldSpec::password("Access token"),
            ],
        };
        let this = Rc::clone(self);
        present_form(
            parent_window(&self.root).as_ref(),
            &spec,
            move |values, completion| {
                let this = Rc::clone(&this);
                let token = values[1].clone();
                this.ctx.clone().run(
                    move |services| async move { services.github.sign_in_with_token(&token).await },
                    move |result| match result {
                        Ok(account) => {
                            completion.success();
                            this.ctx
                                .banner()
                                .show_info(&format!("Signed in to GitHub as {}.", account.login));
                            this.reload();
                        }
                        Err(error) => completion.failure(&user_message(&error)),
                    },
                );
            },
        );
    }

    // ---------------------------------------------------- sign out

    fn confirm_sign_out(self: &Rc<Self>) {
        let dialog = gtk::AlertDialog::builder()
            .message("Sign out of GitHub on this computer?")
            .detail(
                "DevLedger forgets your access token. To revoke it completely, delete it in \
                 your GitHub settings.",
            )
            .buttons(["Cancel", "Sign Out"])
            .cancel_button(0)
            .default_button(0)
            .modal(true)
            .build();
        let this = Rc::clone(self);
        dialog.choose(
            parent_window(&self.root).as_ref(),
            gio::Cancellable::NONE,
            move |answer| {
                if answer.is_ok_and(|button| button == 1) {
                    this.sign_out();
                }
            },
        );
    }

    fn sign_out(self: &Rc<Self>) {
        let this = Rc::clone(self);
        self.ctx.call(
            |services| {
                services.github.sign_out()?;
                // The cached pages belong to the account that just left. The
                // repositories already inventoried stay. A failure here
                // must not turn a successful sign-out into an error.
                if let Err(error) = services.remote.forget_cache() {
                    tracing::warn!(%error, "could not clear the GitHub page cache");
                }
                Ok(())
            },
            move |result| {
                match result {
                    Ok(()) => this.ctx.banner().show_info("Signed out of GitHub."),
                    Err(error) => this.ctx.banner().show_error(&user_message(&error)),
                }
                this.reload();
            },
        );
    }
}

/// The window that shows the sign-in code while the person authorises
/// DevLedger on github.com.
struct DeviceDialog {
    window: gtk::Window,
    closed: Cell<bool>,
}

impl DeviceDialog {
    fn present(
        parent: Option<&gtk::Window>,
        challenge: &DeviceChallenge,
        on_cancel: impl Fn() + 'static,
    ) -> Rc<Self> {
        let window = gtk::Window::builder()
            .title("Sign in to GitHub")
            .modal(true)
            .resizable(false)
            .default_width(420)
            .build();
        window.set_transient_for(parent);

        let status = gtk::Label::builder()
            .label("Waiting for you to authorise DevLedger on GitHub…")
            .xalign(0.0)
            .wrap(true)
            .hexpand(true)
            .css_classes(["dim-label"])
            .build();
        let code = gtk::Label::builder()
            .label(&challenge.user_code)
            .css_classes(["title-1", "monospace"])
            .margin_top(6)
            .margin_bottom(6)
            .build();
        code.update_property(&[gtk::accessible::Property::Label("Sign-in code")]);

        let open = gtk::Button::builder()
            .label("Open GitHub")
            .css_classes(["suggested-action"])
            .build();
        let copy = gtk::Button::with_label("Copy Code");
        let cancel = gtk::Button::with_label("Cancel");

        let uri = challenge.verification_uri.clone();
        open.connect_clicked({
            let (window, status, uri) = (window.clone(), status.clone(), uri.clone());
            move |_| {
                let status = status.clone();
                let manual = uri.clone();
                gtk::UriLauncher::new(&uri).launch(
                    Some(&window),
                    gio::Cancellable::NONE,
                    move |result| {
                        if result.is_err() {
                            status.set_text(&format!(
                                "Couldn’t open your browser. Go to {manual} yourself."
                            ));
                        }
                    },
                );
            }
        });
        copy.connect_clicked({
            let code = challenge.user_code.clone();
            move |button| button.clipboard().set_text(&code)
        });

        let steps = gtk::Label::builder()
            .label("1. Open GitHub and sign in if asked.\n2. Enter this code when prompted:")
            .xalign(0.0)
            .wrap(true)
            .build();
        let actions = gtk::Box::builder().spacing(8).build();
        actions.append(&open);
        actions.append(&copy);

        let waiting = gtk::Box::builder().spacing(8).build();
        waiting.append(&gtk::Spinner::builder().spinning(true).build());
        waiting.append(&status);

        let buttons = gtk::Box::builder().halign(gtk::Align::End).build();
        buttons.append(&cancel);

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(10)
            .margin_top(18)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .build();
        for widget in [
            steps.upcast_ref::<gtk::Widget>(),
            code.upcast_ref(),
            actions.upcast_ref(),
            waiting.upcast_ref(),
            buttons.upcast_ref(),
        ] {
            content.append(widget);
        }
        window.set_child(Some(&content));

        let dialog = Rc::new(Self {
            window: window.clone(),
            closed: Cell::new(false),
        });
        window.connect_close_request({
            let dialog = Rc::clone(&dialog);
            move |_| {
                // Closing the window, by any route, cancels the sign-in.
                if !dialog.closed.replace(true) {
                    on_cancel();
                }
                glib::Propagation::Proceed
            }
        });
        cancel.connect_clicked({
            let window = window.clone();
            move |_| window.close()
        });
        window.present();
        dialog
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_offered_interval_has_distinct_wording_and_maps_back_to_itself() {
        let labels: Vec<String> = GITHUB_REFRESH_CHOICES
            .iter()
            .map(|m| interval_label(*m))
            .collect();
        assert_eq!(
            labels,
            [
                "Never (only when I ask)",
                "Every 15 minutes",
                "Every 30 minutes",
                "Every hour",
                "Every 4 hours"
            ]
        );
        for (index, minutes) in GITHUB_REFRESH_CHOICES.iter().enumerate() {
            assert_eq!(interval_index(*minutes), u32::try_from(index).unwrap());
        }
        // Anything not on the menu shows as "never", the safe default.
        assert_eq!(interval_index(7), 0);
    }

    fn status(state: AccountState, storage: StorageKind, device: bool) -> AccountStatus {
        AccountStatus {
            state,
            storage,
            device_flow_available: device,
        }
    }

    #[test]
    fn signed_in_shows_the_account_and_where_the_token_lives() {
        let text = account_text(&status(
            AccountState::SignedIn {
                login: "octocat".into(),
            },
            StorageKind::Keyring,
            true,
        ));
        assert_eq!(text.headline, "Signed in as octocat");
        assert!(text.signed_in);
        assert!(text.storage_note.contains("system keyring"));
        assert_eq!(text.device_hint, None);
    }

    #[test]
    fn session_only_storage_is_explained_honestly() {
        let text = account_text(&status(
            AccountState::SignedOut,
            StorageKind::SessionOnly,
            true,
        ));
        assert!(text.storage_note.contains("memory only"));
        assert!(
            text.storage_note
                .contains("forgotten when DevLedger closes")
        );
    }

    #[test]
    fn a_missing_client_id_is_explained_only_when_signed_out() {
        let out = account_text(&status(
            AccountState::SignedOut,
            StorageKind::Keyring,
            false,
        ));
        assert!(out.device_hint.unwrap().contains("access token"));
        assert_eq!(out.headline, "Not signed in");

        let signed_in = account_text(&status(
            AccountState::SignedIn { login: "x".into() },
            StorageKind::Keyring,
            false,
        ));
        assert_eq!(signed_in.device_hint, None);
    }
}
