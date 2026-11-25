//! Refreshing the GitHub repository inventory from the UI.
//!
//! One controller is shared by every view that offers a refresh, so only one
//! refresh runs at a time and all views show the same state. It also owns the
//! optional timer: refreshing on a schedule is off unless the person chose an
//! interval in Settings.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use devledger_application::remote::RefreshReport;
use gtk4::glib;

use crate::context::UiContext;
use crate::errors::user_message;

/// How the latest refresh ended.
#[derive(Debug, Clone)]
pub enum RefreshOutcome {
    Done(RefreshReport),
    Failed(String),
}

#[derive(Debug, Clone, Default)]
pub enum RefreshState {
    #[default]
    Idle,
    Running,
    Finished {
        outcome: RefreshOutcome,
        /// Started by the timer rather than by the person; its failures are
        /// recorded but never announced.
        automatic: bool,
    },
}

type Listener = Rc<dyn Fn(&RefreshState)>;

/// Starts and reports on refreshes of the GitHub inventory.
#[derive(Clone)]
pub struct RemoteRefreshController {
    inner: Rc<Inner>,
}

struct Inner {
    ctx: UiContext,
    state: RefCell<RefreshState>,
    listeners: RefCell<Vec<Listener>>,
    timer: RefCell<Option<glib::SourceId>>,
}

impl std::fmt::Debug for RemoteRefreshController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteRefreshController")
            .finish_non_exhaustive()
    }
}

impl RemoteRefreshController {
    #[must_use]
    pub fn new(ctx: UiContext) -> Self {
        Self {
            inner: Rc::new(Inner {
                ctx,
                state: RefCell::default(),
                listeners: RefCell::new(Vec::new()),
                timer: RefCell::new(None),
            }),
        }
    }

    /// Calls `listener` now with the current state, and again on every change.
    pub fn subscribe(&self, listener: impl Fn(&RefreshState) + 'static) {
        let listener: Listener = Rc::new(listener);
        listener(&self.inner.state.borrow());
        self.inner.listeners.borrow_mut().push(listener);
    }

    #[must_use]
    pub fn is_running(&self) -> bool {
        matches!(*self.inner.state.borrow(), RefreshState::Running)
    }

    /// Starts a refresh unless one is already running. `automatic` marks one
    /// started by the timer.
    pub fn start(&self, automatic: bool) {
        if self.is_running() {
            return;
        }
        self.set(&RefreshState::Running);
        let this = self.clone();
        self.inner.ctx.run(
            |services| async move { services.remote.refresh().await },
            move |result| {
                let outcome = match result {
                    Ok(report) => RefreshOutcome::Done(report),
                    Err(error) => RefreshOutcome::Failed(user_message(&error)),
                };
                this.set(&RefreshState::Finished { outcome, automatic });
            },
        );
    }

    /// Sets the automatic refresh interval; `0` turns it off.
    pub fn set_interval_minutes(&self, minutes: u32) {
        if let Some(previous) = self.inner.timer.borrow_mut().take() {
            previous.remove();
        }
        if minutes == 0 {
            return;
        }
        let weak: Weak<Inner> = Rc::downgrade(&self.inner);
        let source = glib::timeout_add_seconds_local(minutes.saturating_mul(60), move || {
            match weak.upgrade() {
                Some(inner) => {
                    Self { inner }.start(true);
                    glib::ControlFlow::Continue
                }
                // The window is gone.
                None => glib::ControlFlow::Break,
            }
        });
        *self.inner.timer.borrow_mut() = Some(source);
    }

    fn set(&self, state: &RefreshState) {
        state.clone_into(&mut self.inner.state.borrow_mut());
        // Copy the list so a listener may subscribe or trigger changes.
        let listeners: Vec<Listener> = self.inner.listeners.borrow().clone();
        for listener in listeners {
            listener(state);
        }
    }
}
