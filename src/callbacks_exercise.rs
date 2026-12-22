use slint::{ComponentHandle, Global};

use crate::push::push_exercise;
use crate::state::{Shared, lock};
use crate::{AppWindow, Exercise};

pub fn register(window: &AppWindow, state: &Shared) {
    let view = Exercise::get(window);
    {
        let state = state.clone();
        let weak = window.as_weak();
        view.on_set_start_month(move |month| {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut st = lock(&state);
            st.storage.data.books.fiscal_start = u8::try_from(month.clamp(1, 12)).unwrap_or(1);
            st.storage.save();
            push_exercise(&w, &st);
        });
    }
}
