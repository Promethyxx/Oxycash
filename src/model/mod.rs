use crate::money::Money;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};

// --- Constants
pub const NO_VAT: &str = "none";

pub const MONTHS: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAI", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];

pub const MNAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

mod books;
mod category;
mod data;
mod dates;
mod debt;
mod doc;
mod export;
mod line;
mod member;
mod month;
mod projection;
mod rates;
mod savings;
#[cfg(test)]
mod stamp_tests;
mod tabs;
#[cfg(test)]
mod tests;

pub use books::*;
pub use category::*;
pub use data::*;
pub use dates::*;
pub use debt::*;
pub use doc::{BASE_YEAR, doc, split_doc};
pub use export::*;
pub use line::*;
pub use member::*;
pub use month::*;
pub use projection::*;
pub use rates::*;
pub use savings::*;
pub use tabs::*;

// --- Keys
/// What the interface calls an entry by: its id, or its place until it is first saved.
pub fn key_of(id: &str, index: usize) -> String {
    if id.is_empty() {
        format!("#{index}")
    } else {
        id.to_string()
    }
}

/// Where the entry called `key` is now.
pub fn position_of<'a>(mut ids: impl Iterator<Item = &'a str>, key: &str) -> Option<usize> {
    match key.strip_prefix('#') {
        Some(place) => {
            let place = place.parse().ok()?;
            ids.nth(place).map(|_| place)
        }
        None => ids.position(|id| id == key),
    }
}

// --- Primitives
pub(super) fn is_false(b: &bool) -> bool {
    !*b
}

pub(super) fn is_never(time: &u64) -> bool {
    *time == 0
}

pub(super) fn is_zero_rate(rate: &f64) -> bool {
    *rate == 0.0
}
