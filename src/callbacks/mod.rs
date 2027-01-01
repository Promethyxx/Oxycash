pub mod budget;
pub mod cloud;
pub mod conflicts;
pub mod data;
pub mod details;
pub mod exercise;
pub mod misc;
pub mod rates;
pub mod rebates;
pub mod settings;
pub mod sync;

use std::sync::Arc;

use slint::{ComponentHandle, Weak};

use crate::AppWindow;
use crate::state::Shared;

/// What every action of the window needs.
#[derive(Clone)]
pub struct Cx {
    pub window: Weak<AppWindow>,
    pub state: Shared,
}

impl Cx {
    pub fn new(window: &AppWindow, state: &Shared) -> Self {
        Self {
            window: window.as_weak(),
            state: Arc::clone(state),
        }
    }
}

/// A callback that runs with the window and the locked state, and does nothing once the
/// window is gone. The names after the first two are those of the callback arguments.
macro_rules! handler {
    ($cx:expr, |$window:ident, $state:ident $(, $arg:ident)*| $body:expr) => {{
        let cx: crate::callbacks::Cx = $cx.clone();
        move |$($arg),*| {
            let Some($window) = cx.window.upgrade() else {
                return Default::default();
            };
            #[allow(unused_mut)]
            let mut $state = crate::state::lock(&cx.state);
            $body
        }
    }};
}

pub(crate) use handler;
