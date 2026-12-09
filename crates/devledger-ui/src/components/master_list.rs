use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::rc::Rc;

use gtk4 as gtk;
use gtk4::prelude::*;
use gtk4::{gio, glib};

use super::StateStack;

type RetrySlot = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

/// What a list row displays.
#[derive(Debug, Clone, Default)]
pub struct RowContent {
    pub title: String,
    pub subtitle: String,
    /// Render the row in a muted style (for example, archived items).
    pub dimmed: bool,
}

/// Static configuration of a [`MasterList`].
pub struct MasterListConfig<T> {
    pub row: fn(&T) -> RowContent,
    /// Lower-case text that the search box matches against.
    pub search_text: fn(&T) -> String,
    pub search_placeholder: &'static str,
    pub empty_icon: &'static str,
    pub empty_title: &'static str,
    pub empty_description: &'static str,
}

/// A searchable, selectable list of items of type `T`, with loading, empty
/// and error states built in.
///
/// Backed by a `gio::ListStore` + `FilterListModel` + `ListView`, so it
/// recycles row widgets and scales to large inventories.
pub struct MasterList<T: 'static> {
    root: gtk::Box,
    toolbar: gtk::Box,
    secondary: gtk::Box,
    store: gio::ListStore,
    filtered: gtk::FilterListModel,
    selection: gtk::SingleSelection,
    view: gtk::ListView,
    search: gtk::SearchEntry,
    reveal_next: Cell<bool>,
    state: StateStack,
    config: MasterListConfig<T>,
    loaded: Cell<bool>,
    suppress: Rc<Cell<bool>>,
    retry: RetrySlot,
    marker: PhantomData<T>,
}

impl<T: 'static> std::fmt::Debug for MasterList<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MasterList").finish_non_exhaustive()
    }
}

impl<T: 'static> MasterList<T> {
    /// Creates the list. Register what "Try Again" does with
    /// [`connect_retry`](Self::connect_retry) once the owning view exists.
    pub fn new(config: MasterListConfig<T>) -> Rc<Self> {
        Self::with_title_ellipsis(config, gtk::pango::EllipsizeMode::End)
    }

    /// Like [`new`](Self::new), choosing where a too-long title is cut.
    ///
    /// Names that share a long prefix (branches such as `feature/topic-1-…`)
    /// stay distinguishable when the middle is elided instead of the end.
    pub fn with_title_ellipsis(
        config: MasterListConfig<T>,
        title_ellipsis: gtk::pango::EllipsizeMode,
    ) -> Rc<Self> {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();

        let query = Rc::new(RefCell::new(String::new()));
        let search_text = config.search_text;
        let filter = gtk::CustomFilter::new({
            let query = Rc::clone(&query);
            move |object| {
                let query = query.borrow();
                if query.is_empty() {
                    return true;
                }
                object
                    .downcast_ref::<glib::BoxedAnyObject>()
                    .is_some_and(|boxed| search_text(&boxed.borrow::<T>()).contains(query.as_str()))
            }
        });
        let filtered = gtk::FilterListModel::new(Some(store.clone()), Some(filter.clone()));
        let selection = gtk::SingleSelection::builder()
            .model(&filtered)
            .autoselect(false)
            .can_unselect(true)
            .build();

        let list_view = gtk::ListView::builder()
            .model(&selection)
            .factory(&row_factory(config.row, title_ellipsis))
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .child(&list_view)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        let retry: RetrySlot = Rc::default();
        let state = StateStack::new(&scroller, {
            let retry = Rc::clone(&retry);
            move || {
                let handler = retry.borrow().clone();
                if let Some(handler) = handler {
                    handler();
                }
            }
        });

        let search = gtk::SearchEntry::builder()
            .placeholder_text(config.search_placeholder)
            .hexpand(true)
            .build();
        let toolbar = gtk::Box::builder().spacing(6).build();
        toolbar.append(&search);

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["dl-list-pane"])
            .build();
        let secondary = gtk::Box::builder().spacing(6).visible(false).build();
        // One tinted band holds the search box and any filters under it.
        let header = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .css_classes(["dl-list-toolbar"])
            .build();
        header.append(&toolbar);
        header.append(&secondary);
        root.append(&header);
        root.append(state.widget());

        let this = Rc::new(Self {
            root,
            toolbar,
            secondary,
            store,
            filtered,
            selection,
            view: list_view,
            search: search.clone(),
            reveal_next: Cell::new(false),
            state,
            config,
            loaded: Cell::new(false),
            suppress: Rc::new(Cell::new(false)),
            retry,
            marker: PhantomData,
        });

        search.connect_search_changed({
            let this = Rc::clone(&this);
            move |entry| {
                *query.borrow_mut() = entry.text().to_lowercase();
                filter.changed(gtk::FilterChange::Different);
                this.refresh_state();
            }
        });
        this
    }

    #[must_use]
    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Empties the search box so no item is hidden by it.
    pub fn clear_search(&self) {
        self.search.set_text("");
    }

    /// Scrolls the selected item into view the next time items are set and
    /// the selection is found. One-shot, so a later refresh never moves the
    /// list under someone who has scrolled elsewhere.
    pub fn reveal_selection_on_next_load(&self) {
        self.reveal_next.set(true);
    }

    /// Adds a button to an optional second row below the search box.
    pub fn add_secondary(&self, widget: &impl IsA<gtk::Widget>) {
        self.secondary.append(widget);
        self.secondary.set_visible(true);
    }

    /// Sets the action behind the error page's "Try Again" button.
    pub fn connect_retry(&self, handler: impl Fn() + 'static) {
        *self.retry.borrow_mut() = Some(Rc::new(handler));
    }

    /// Row of controls above the list; views append their own buttons here.
    #[must_use]
    pub fn toolbar(&self) -> &gtk::Box {
        &self.toolbar
    }

    /// Shows the loading page, but only until the first load has finished so
    /// that refreshing never blanks a list the user is looking at.
    pub fn show_loading_if_first_load(&self) {
        if !self.loaded.get() {
            self.state.show_loading();
        }
    }

    pub fn show_error(&self, message: &str) {
        self.state.show_error(message);
    }

    /// Replaces the items. Returns `true` if an item matching `reselect` was
    /// found and selected again (selection signals are suppressed meanwhile;
    /// the caller refreshes its detail pane explicitly).
    pub fn set_items(&self, items: Vec<T>, reselect: impl Fn(&T) -> bool) -> bool {
        self.suppress.set(true);
        self.store.remove_all();
        let objects: Vec<glib::BoxedAnyObject> =
            items.into_iter().map(glib::BoxedAnyObject::new).collect();
        self.store.extend_from_slice(&objects);

        let position = (0..self.filtered.n_items()).find(|&index| {
            self.filtered
                .item(index)
                .and_downcast::<glib::BoxedAnyObject>()
                .is_some_and(|boxed| reselect(&boxed.borrow::<T>()))
        });
        self.selection
            .set_selected(position.unwrap_or(gtk::INVALID_LIST_POSITION));
        self.suppress.set(false);

        self.loaded.set(true);
        self.refresh_state();
        if let Some(position) = position {
            if self.reveal_next.replace(false) {
                self.view
                    .scroll_to(position, gtk::ListScrollFlags::NONE, None);
            }
        }
        position.is_some()
    }

    /// Calls `f` whenever the user changes the selection (`None` = cleared).
    pub fn connect_selection_changed(&self, f: impl Fn(Option<&T>) + 'static) {
        let suppress = Rc::clone(&self.suppress);
        self.selection.connect_selected_notify(move |selection| {
            if suppress.get() {
                return;
            }
            match selection
                .selected_item()
                .and_downcast::<glib::BoxedAnyObject>()
            {
                Some(boxed) => f(Some(&boxed.borrow::<T>())),
                None => f(None),
            }
        });
    }

    fn refresh_state(&self) {
        if !self.loaded.get() {
            return;
        }
        if self.store.n_items() == 0 {
            self.state.show_empty(
                self.config.empty_icon,
                self.config.empty_title,
                self.config.empty_description,
            );
        } else if self.filtered.n_items() == 0 {
            self.state.show_empty(
                "edit-find-symbolic",
                "No matches",
                "Nothing matches your search. Try different words.",
            );
        } else {
            self.state.show_content();
        }
    }
}

fn row_factory<T: 'static>(
    row: fn(&T) -> RowContent,
    title_ellipsis: gtk::pango::EllipsizeMode,
) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();

    factory.connect_setup(move |_, object| {
        let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let title = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(title_ellipsis)
            .css_classes(["dl-row-title"])
            .build();
        let subtitle = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["dim-label", "caption"])
            .build();
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(8)
            .margin_end(8)
            .build();
        content.append(&title);
        content.append(&subtitle);
        item.set_child(Some(&content));
    });

    factory.connect_bind(move |_, object| {
        let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(boxed) = item.item().and_downcast::<glib::BoxedAnyObject>() else {
            return;
        };
        let Some(content) = item.child().and_downcast::<gtk::Box>() else {
            return;
        };
        let (Some(title), Some(subtitle)) = (
            content.first_child().and_downcast::<gtk::Label>(),
            content.last_child().and_downcast::<gtk::Label>(),
        ) else {
            return;
        };

        let row = row(&boxed.borrow::<T>());
        title.set_text(&row.title);
        subtitle.set_text(&row.subtitle);
        subtitle.set_visible(!row.subtitle.is_empty());
        if row.dimmed {
            title.add_css_class("dim-label");
        } else {
            title.remove_css_class("dim-label");
        }
    });
    factory
}
