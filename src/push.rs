// oxycash-rs - push.rs
// push_* functions: transfer AppState data into Slint window properties.
mod categories;
mod charts;
mod conflicts;
mod data;
mod debts;
mod exercise;
mod expenses;
mod journal;
mod members;
mod month;
mod projection;
mod rates;
mod rebates;
mod savings;
mod settings;
mod translations;

pub use categories::push_categories;
pub use charts::push_charts;
pub use conflicts::{entries as conflict_entries, push_conflicts};
pub use data::{push_data, push_status};
pub use debts::push_debts;
pub use exercise::{push_exercise, push_month_lock};
pub use expenses::push_expenses;
pub use journal::push_journal;
pub use members::push_members;
pub use month::{push_details, push_month, push_register};
pub use projection::push_projection;
pub use rates::push_rates;
pub use rebates::{FREQUENCIES, bills, push_rebates};
pub use savings::push_savings;
pub use settings::{
    DROPBOX, GOOGLE, NEXTCLOUD, ONEDRIVE, push_currencies, push_last_success, push_settings,
    show_tutorial_if_due,
};
pub use translations::push_i18n;
