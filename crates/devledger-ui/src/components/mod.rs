//! Reusable widgets shared by several views.

mod banner;
mod form_dialog;
mod icon;
mod master_list;
mod path_list;
mod state_stack;
mod status_page;

pub use banner::Banner;
pub use form_dialog::{FieldSpec, FormSpec, present_form};
pub use icon::first_available;
pub use master_list::{MasterList, MasterListConfig, RowContent};
pub use path_list::PathList;
pub use state_stack::StateStack;
pub use status_page::status_page;
