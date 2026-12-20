//! Reusable widgets shared by several views.

mod action_bar;
mod banner;
pub mod card;
mod detail_reader;
mod fit_width;
mod form_dialog;
mod icon;
mod master_list;
mod path_list;
mod state_stack;
mod status_page;

pub use action_bar::{ActionBar, delete_button};
pub use banner::Banner;
pub use card::{Card, Source, chip};
pub use detail_reader::{DetailReader, ReaderLabels};
pub use fit_width::fit_width;
pub use form_dialog::{FieldSpec, FormSpec, present_form};
pub use icon::first_available;
pub use master_list::{MasterList, MasterListConfig, RowContent};
pub use path_list::PathList;
pub use state_stack::StateStack;
pub use status_page::status_page;
