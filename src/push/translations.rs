// oxycash-rs - push/translations.rs
// The body is written by build.rs from the keys of i18n/en.toml.
use slint::Global;

use crate::i18n;
use crate::{AppWindow, I18n};

include!(concat!(env!("OUT_DIR"), "/translations.rs"));
