//! Back and forward through the places the person has been (spec §8.2).
//!
//! Pure data and logic, no widgets: the window feeds it every place the
//! person goes to and replays places when they step back or forward.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use devledger_application::ports::SearchTarget;

use crate::navigation::Section;

/// The most places remembered; the oldest are forgotten first.
const MAX_PLACES: usize = 100;

/// Somewhere the person can go back to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// A section as a whole.
    Section(Section),
    /// One item inside a section, reached by search or by a link.
    Target(SearchTarget),
}

/// An ordered list of places with a current position.
#[derive(Debug, Clone)]
pub struct History<T> {
    places: Vec<T>,
    position: usize,
    limit: usize,
}

impl<T: Copy + PartialEq> History<T> {
    #[must_use]
    pub fn new(limit: usize) -> Self {
        Self {
            places: Vec::new(),
            position: 0,
            limit: limit.max(1),
        }
    }

    #[must_use]
    pub fn current(&self) -> Option<T> {
        self.places.get(self.position).copied()
    }

    /// Records arriving somewhere new. Going where the person already is
    /// changes nothing; anything that was "forward" is forgotten.
    pub fn visit(&mut self, place: T) {
        if self.current() == Some(place) {
            return;
        }
        if !self.places.is_empty() {
            self.places.truncate(self.position + 1);
        }
        self.places.push(place);
        if self.places.len() > self.limit {
            self.places.remove(0);
        }
        self.position = self.places.len() - 1;
    }

    #[must_use]
    pub fn can_go_back(&self) -> bool {
        self.position > 0
    }

    #[must_use]
    pub fn can_go_forward(&self) -> bool {
        self.position + 1 < self.places.len()
    }

    /// Moves one place back and returns it.
    pub fn back(&mut self) -> Option<T> {
        if !self.can_go_back() {
            return None;
        }
        self.position -= 1;
        self.current()
    }

    /// Moves one place forward and returns it.
    pub fn forward(&mut self) -> Option<T> {
        if !self.can_go_forward() {
            return None;
        }
        self.position += 1;
        self.current()
    }
}

/// Which way a step goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Back,
    Forward,
}

/// Shared by the window's sidebar, search and link handlers.
pub struct Navigator {
    history: RefCell<History<Place>>,
    /// True while a step is replaying or a jump is recording itself, so the
    /// section change it causes is not recorded a second time.
    muted: Cell<bool>,
    on_change: RefCell<Option<Rc<dyn Fn()>>>,
}

impl Navigator {
    #[must_use]
    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            history: RefCell::new(History::new(MAX_PLACES)),
            muted: Cell::new(false),
            on_change: RefCell::new(None),
        })
    }

    /// Called after every change, so buttons can follow `can_go_*`.
    pub fn connect_changed(&self, listener: Rc<dyn Fn()>) {
        *self.on_change.borrow_mut() = Some(listener);
    }

    /// Records a place, unless a step or jump is in progress.
    pub fn record(&self, place: Place) {
        if self.muted.get() {
            return;
        }
        self.history.borrow_mut().visit(place);
        self.notify();
    }

    /// Runs `action` without anything it causes being recorded.
    pub fn quietly<R>(&self, action: impl FnOnce() -> R) -> R {
        let before = self.muted.replace(true);
        let result = action();
        self.muted.set(before);
        result
    }

    #[must_use]
    pub fn can_go_back(&self) -> bool {
        self.history.borrow().can_go_back()
    }

    #[must_use]
    pub fn can_go_forward(&self) -> bool {
        self.history.borrow().can_go_forward()
    }

    /// Moves one place and asks `replay` to show it. When `replay` refuses
    /// (it returns `false`, for example because something is being edited)
    /// the position is put back, so a refused step changes nothing.
    pub fn step(&self, step: Step, replay: impl FnOnce(Place) -> bool) {
        let place = {
            let mut history = self.history.borrow_mut();
            match step {
                Step::Back => history.back(),
                Step::Forward => history.forward(),
            }
        };
        let Some(place) = place else { return };
        if !self.quietly(|| replay(place)) {
            let mut history = self.history.borrow_mut();
            match step {
                Step::Back => history.forward(),
                Step::Forward => history.back(),
            };
        }
        self.notify();
    }

    fn notify(&self) {
        let listener = self.on_change.borrow().clone();
        if let Some(listener) = listener {
            listener();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history(limit: usize, visits: &[u32]) -> History<u32> {
        let mut history = History::new(limit);
        for visit in visits {
            history.visit(*visit);
        }
        history
    }

    #[test]
    fn an_empty_history_goes_nowhere() {
        let mut history = History::<u32>::new(10);
        assert_eq!(history.current(), None);
        assert!(!history.can_go_back() && !history.can_go_forward());
        assert_eq!(history.back(), None);
        assert_eq!(history.forward(), None);
    }

    #[test]
    fn one_place_has_nowhere_to_go_back_to() {
        let history = history(10, &[1]);
        assert_eq!(history.current(), Some(1));
        assert!(!history.can_go_back());
    }

    #[test]
    fn back_and_forward_walk_the_visits_in_order() {
        let mut history = history(10, &[1, 2, 3]);
        assert_eq!(history.back(), Some(2));
        assert_eq!(history.back(), Some(1));
        assert_eq!(history.back(), None);
        assert_eq!(history.current(), Some(1));
        assert_eq!(history.forward(), Some(2));
        assert_eq!(history.forward(), Some(3));
        assert_eq!(history.forward(), None);
        assert_eq!(history.current(), Some(3));
    }

    #[test]
    fn visiting_where_you_already_are_is_not_a_new_place() {
        let mut history = history(10, &[1, 1, 2, 2]);
        assert_eq!(history.back(), Some(1));
        assert_eq!(history.back(), None);
    }

    #[test]
    fn going_back_to_an_earlier_place_again_later_is_a_new_visit() {
        let mut history = history(10, &[1, 2, 1]);
        assert_eq!(history.back(), Some(2));
        assert_eq!(history.back(), Some(1));
    }

    #[test]
    fn a_new_visit_forgets_what_was_forward() {
        let mut history = history(10, &[1, 2, 3]);
        history.back();
        history.back();
        history.visit(9);
        assert!(!history.can_go_forward());
        assert_eq!(history.back(), Some(1));
        assert_eq!(history.forward(), Some(9));
        assert_eq!(history.forward(), None);
    }

    #[test]
    fn the_oldest_places_are_forgotten_past_the_limit() {
        let mut history = history(3, &[1, 2, 3, 4, 5]);
        assert_eq!(history.current(), Some(5));
        assert_eq!(history.back(), Some(4));
        assert_eq!(history.back(), Some(3));
        assert_eq!(history.back(), None);
    }

    #[test]
    fn a_limit_of_zero_still_keeps_the_current_place() {
        let history = history(0, &[1, 2]);
        assert_eq!(history.current(), Some(2));
        assert!(!history.can_go_back());
    }

    // ---------------------------------------------------------- Navigator

    fn at(section: Section) -> Place {
        Place::Section(section)
    }

    fn navigator(places: &[Place]) -> Rc<Navigator> {
        let navigator = Navigator::new();
        for place in places {
            navigator.record(*place);
        }
        navigator
    }

    #[test]
    fn stepping_shows_the_place_and_moves_the_position() {
        let navigator = navigator(&[
            at(Section::Overview),
            at(Section::Journal),
            at(Section::Settings),
        ]);
        let mut shown = Vec::new();
        navigator.step(Step::Back, |place| {
            shown.push(place);
            true
        });
        assert_eq!(shown, [at(Section::Journal)]);
        assert!(navigator.can_go_back() && navigator.can_go_forward());
        navigator.step(Step::Forward, |place| {
            shown.push(place);
            true
        });
        assert_eq!(shown[1], at(Section::Settings));
        assert!(!navigator.can_go_forward());
    }

    #[test]
    fn a_refused_step_changes_nothing() {
        let navigator = navigator(&[at(Section::Overview), at(Section::Journal)]);
        navigator.step(Step::Back, |_| false);
        assert!(navigator.can_go_back(), "still at the later place");
        assert!(!navigator.can_go_forward());
        // and the same in the other direction
        navigator.step(Step::Back, |_| true);
        navigator.step(Step::Forward, |_| false);
        assert!(navigator.can_go_forward(), "still at the earlier place");
        assert!(!navigator.can_go_back());
    }

    #[test]
    fn nothing_is_recorded_while_a_step_is_replaying() {
        let navigator = navigator(&[at(Section::Overview), at(Section::Journal)]);
        let inner = Rc::clone(&navigator);
        navigator.step(Step::Back, move |place| {
            // showing a place makes the sidebar report a section change
            inner.record(at(Section::Settings));
            inner.record(place);
            true
        });
        assert!(navigator.can_go_forward(), "forward is still there");
        assert!(!navigator.can_go_back());
    }

    #[test]
    fn quietly_mutes_only_for_its_duration_and_nests() {
        let navigator = navigator(&[at(Section::Overview)]);
        navigator.quietly(|| {
            navigator.quietly(|| navigator.record(at(Section::Journal)));
            navigator.record(at(Section::Decisions));
        });
        assert!(!navigator.can_go_back(), "nothing recorded inside");
        navigator.record(at(Section::Settings));
        assert!(navigator.can_go_back(), "recording works again after");
    }

    #[test]
    fn the_listener_hears_about_every_change() {
        let heard = Rc::new(Cell::new(0));
        let navigator = Navigator::new();
        navigator.connect_changed({
            let heard = Rc::clone(&heard);
            Rc::new(move || heard.set(heard.get() + 1))
        });
        navigator.record(at(Section::Overview));
        navigator.record(at(Section::Journal));
        assert_eq!(heard.get(), 2);
        navigator.step(Step::Back, |_| true);
        assert_eq!(heard.get(), 3);
        navigator.step(Step::Back, |_| true); // nothing further back
        assert_eq!(heard.get(), 3);
        navigator.step(Step::Forward, |_| false); // refused: position restored
        assert_eq!(heard.get(), 4);
    }
}
